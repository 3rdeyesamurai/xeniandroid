package com.xenia.fold7.drivers

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.xenia.fold7.core.KeyValueStore
import com.xenia.fold7.nativebridge.DriverBridge
import com.xenia.fold7.nativebridge.DriverInfo
import com.xenia.fold7.nativebridge.DriverVerifyStatus
import com.xenia.fold7.nativebridge.XeStatus
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.InputStream
import com.xenia.fold7.nativebridge.isOk

/** A user-chosen driver ZIP. Stream and detached fd are opened separately so hashing never consumes the handoff fd. */
interface DriverZipSource {
    val displayName: String

    fun openStream(): InputStream

    /** Opens a new fd and detaches it; ownership transfers to native on [DriverBridge.importZip]. */
    fun openDetachedFd(): Int
}

/** Supplies the manifest JSON (bundled asset in the app; a string in tests). */
fun interface ManifestProvider {
    fun readJson(): String
}

/** Outcome of provisioning one pinned bundled driver (hash the packaged ZIP, then import it into native with the pin). */
private sealed interface BundledProvision {
    /** Packaged bytes do not match the manifest pin: the driver is listed as Mismatch and never loaded. */
    data class DigestMismatch(val actualSha256: String) : BundledProvision
}

/** An activation waiting for the user's explicit OK because the driver is not Verified (ED lock 5). */
data class PendingDriverConfirmation(val driverId: String, val displayName: String, val kind: DriverBadgeKind)

data class DriverManagerUiState(
    val registry: DriverRegistry = DriverRegistry(),
    val manifestError: String? = null,
    /** True while the bundled artifact digest is still `PENDING_M0_ARTIFACT_PIN`. */
    val bundledPinPending: Boolean = false,
    val importInProgress: Boolean = false,
    /** Set when the user chose an unverified (or pending-pin) driver; the UI must show the confirmation dialog. */
    val pendingConfirmation: PendingDriverConfirmation? = null,
    /** One-shot human-readable result of the last action; UI shows it and calls [DriverManagerViewModel.consumeMessage]. */
    val message: String? = null,
)

class DriverManagerViewModel(
    private val bridge: DriverBridge,
    private val manifestProvider: ManifestProvider,
    private val store: KeyValueStore,
    private val nativeLibDir: String,
    private val ioDispatcher: CoroutineDispatcher = Dispatchers.IO,
    private val bundledAssets: BundledDriverAssets = BundledDriverAssets.None,
) : ViewModel() {
    private val manifestJson: String = runCatching { manifestProvider.readJson() }.getOrDefault("")
    private val manifestResult = if (manifestJson.isEmpty()) {
        ManifestParseResult.Failure("driver manifest asset missing")
    } else {
        DriverManifestParser.parse(manifestJson)
    }
    private val manifest: DriverManifest? = (manifestResult as? ManifestParseResult.Success)?.manifest

    private val _state = MutableStateFlow(DriverManagerUiState())
    val state: StateFlow<DriverManagerUiState> = _state.asStateFlow()

    /** Pinned bundled drivers whose packaged bytes failed the pin; replaced wholesale, read from refresh(). */
    @Volatile
    private var provisionFailures: Map<String, BundledProvision.DigestMismatch> = emptyMap()

    init {
        refresh()
        provisionBundled()
    }

    /**
     * Hashes each pinned bundled ZIP and imports it into native with the pin as the expected SHA-256, off the main thread.
     * The result is visible through [refresh]: a driver is Verified only because native itself hashed the same packaged bytes
     * and agreed with the pin. A digest mismatch is listed as Mismatch (blocked); a missing asset or native failure is
     * reported once as a message and the driver is simply not listed (it cannot be selected).
     */
    private fun provisionBundled() {
        val m = manifest ?: return
        val pinned = m.knownGoodDrivers.filter { it.hasPinnedSha }
        if (pinned.isEmpty()) return
        viewModelScope.launch {
            val problems = withContext(ioDispatcher) {
                val failures = mutableMapOf<String, BundledProvision.DigestMismatch>()
                val notes = mutableListOf<String>()
                for (k in pinned) {
                    if (bridge.list().any { Sha256.matches(it.sha256Hex, k.zipSha256) }) continue
                    val actual = try {
                        bundledAssets.openStream(k.bundledAssetPath)?.use { Sha256.hexOf(it) }
                    } catch (e: java.io.IOException) {
                        notes += "Could not read bundled driver ${k.driverId}: ${e.message}"
                        continue
                    }
                    if (actual == null) {
                        notes += "Bundled driver ${k.driverId} is not packaged in this build"
                        continue
                    }
                    if (!Sha256.matches(actual, k.zipSha256)) {
                        failures[k.driverId] = BundledProvision.DigestMismatch(actual)
                        continue
                    }
                    val fd = try {
                        bundledAssets.openDetachedFd(k.bundledAssetPath)
                    } catch (e: java.io.IOException) {
                        notes += "Could not open bundled driver ${k.driverId}: ${e.message}"
                        continue
                    }
                    val result = try {
                        bridge.importZip(fd, k.zipSha256)
                    } catch (e: UnsatisfiedLinkError) {
                        notes += "Native driver loader is not available in this build"
                        continue
                    }
                    if (!result.status.isOk || result.info?.status != DriverVerifyStatus.Verified) {
                        notes += "Bundled driver ${k.driverId} was not accepted by native (${result.status.name})"
                    }
                }
                provisionFailures = failures
                notes
            }
            refresh()
            maybeActivateBundledDefault()
            problems.firstOrNull()?.let(::message)
        }
    }

    /** First run: mirror native's default (first registered driver) when it is a Verified bundled one; never loads Vulkan. */
    private fun maybeActivateBundledDefault() {
        val reg = _state.value.registry
        if (reg.activeId != null) return
        val candidate = reg.drivers.firstOrNull { it.isBundled && DriverBadgeKind.of(it) == DriverBadgeKind.Verified } ?: return
        select(candidate.driverId)
    }

    /**
     * Rebuilds the list from native (authoritative) plus bundled manifest entries, restoring persisted pointers.
     * A native row whose digest equals a pinned manifest digest *and* that native verified is the bundled driver: it takes the
     * manifest's display name and Mesa commit and is flagged bundled (it cannot be deleted). Verified is never synthesized here.
     */
    fun refresh() {
        val known = manifest?.knownGoodDrivers.orEmpty()
        val native = bridge.list().map { n ->
            val k = if (n.status == DriverVerifyStatus.Verified) manifest?.findBySha(n.sha256Hex) else null
            if (k == null) n else n.copy(displayName = k.displayName, mesaCommit = k.mesaMinCommit, isBundled = true)
        }
        val bundled = known
            .filter { k -> native.none { it.driverId == k.driverId || (k.hasPinnedSha && Sha256.matches(it.sha256Hex, k.zipSha256)) } }
            .mapNotNull { k ->
                when {
                    !k.hasPinnedSha -> placeholder(k, "", DriverVerifyStatus.Unverified)
                    provisionFailures[k.driverId] != null ->
                        placeholder(k, provisionFailures.getValue(k.driverId).actualSha256, DriverVerifyStatus.Mismatch)
                    else -> null // pinned but not (yet) verified by native: not listed, cannot be selected or shown as Verified
                }
            }
        val restored = DriverRegistry(
            sysmemFallback = store.getBoolean(KEY_SYSMEM, manifest?.knownGoodDrivers?.firstOrNull()?.defaultTuDebugSysmem ?: false),
            activeId = store.getString(KEY_ACTIVE),
            lastKnownGoodId = store.getString(KEY_LKG),
        ).withDrivers(native + bundled)
        _state.update {
            it.copy(
                registry = restored,
                manifestError = (manifestResult as? ManifestParseResult.Failure)?.reason,
                bundledPinPending = manifest?.knownGoodDrivers.orEmpty().any { k -> !k.hasPinnedSha },
            )
        }
    }

    private fun placeholder(k: KnownGoodDriver, sha: String, status: DriverVerifyStatus) = DriverInfo(
        driverId = k.driverId,
        displayName = k.displayName,
        sha256Hex = sha,
        mesaCommit = k.mesaMinCommit,
        status = status,
        isBundled = true,
    )

    fun importZip(source: DriverZipSource, expectedSha256: String? = null) {
        val m = manifest ?: return message("Cannot import: ${(manifestResult as? ManifestParseResult.Failure)?.reason}")
        val expected = expectedSha256?.trim()?.takeIf { it.isNotEmpty() }
        if (expected != null && !Sha256.isValidHex(expected)) return message("Expected SHA-256 must be 64 hex characters")
        _state.update { it.copy(importInProgress = true) }
        viewModelScope.launch {
            val outcome = withContext(ioDispatcher) { runImport(source, m, expected) }
            _state.update { it.copy(importInProgress = false) }
            outcome?.let(::message)
        }
    }

    /** Returns a user-facing message, or null if there is nothing to say. Runs off the main thread. */
    private fun runImport(source: DriverZipSource, m: DriverManifest, expected: String?): String? {
        val sha = try {
            source.openStream().use { Sha256.hexOf(it) }
        } catch (e: java.io.IOException) {
            return "Could not read ${source.displayName}: ${e.message}"
        }
        val verdict = DriverVerifier.classify(sha, m, expectedSha256 = expected)
        if (verdict.status == DriverVerifyStatus.Mismatch) {
            // Blocked before any native call: no fd is opened, nothing is extracted.
            return "Blocked ${source.displayName}: ${verdict.reason}"
        }
        val fd = try {
            source.openDetachedFd()
        } catch (e: java.io.IOException) {
            return "Could not open ${source.displayName}: ${e.message}"
        }
        val result = try {
            // Native verifies against this digest: the user's expected value, or the manifest pin when the ZIP is the known-good one.
            bridge.importZip(fd, expected ?: m.findBySha(sha)?.zipSha256.orEmpty())
        } catch (e: UnsatisfiedLinkError) {
            return "Native driver loader is not available in this build"
        }
        val info = result.info
        if (!result.status.isOk || info == null) {
            return "Import rejected (${result.status.name}) for ${source.displayName}"
        }
        // Native owns the authoritative digest; blank means it did not compute one (fake bridge).
        val nativeSha = info.sha256Hex.takeIf { it.isNotBlank() }
        val shaDisagrees = nativeSha != null && !Sha256.matches(nativeSha, sha)
        val status = when {
            shaDisagrees -> DriverVerifyStatus.Mismatch
            else -> maxOf(verdict.status, info.status) // stricter wins: Verified < Unverified < Mismatch
        }
        val finalInfo = info.copy(sha256Hex = sha, status = status)
        var text: String? = null
        _state.update { s ->
            when (val c = s.registry.add(finalInfo)) {
                is DriverRegistry.Change.Updated -> s.copy(registry = c.registry).also { text = "Imported ${finalInfo.displayName} (${status.name})" }
                is DriverRegistry.Change.Rejected -> s.also { text = c.reason }
            }
        }
        return text
    }

    /** Makes [driverId] active in native and mirrors it locally; persists the pointer. */
    fun select(driverId: String) {
        val status = bridge.selectActive(driverId)
        if (!status.isOk) return message("Could not select driver (${status.name})")
        applyChange(_state.value.registry.select(driverId))
    }

    /**
     * The only way the UI selects a driver. Verified drivers activate immediately; Unverified and pending-pin drivers
     * open the confirmation dialog first ([confirmPendingActivation] continues); Mismatch is blocked and never reaches
     * native. A pending-pin bundled driver is never reported as Verified (see [DriverBadgeKind.of]).
     */
    fun requestActivate(driverId: String) {
        val driver = _state.value.registry.find(driverId) ?: return message("Unknown driver $driverId")
        val kind = DriverBadgeKind.of(driver)
        when {
            kind.isBlocked -> message("${driver.displayName} is blocked: its SHA-256 does not match, so it is never loaded.")
            kind.requiresConfirmation -> _state.update { it.copy(pendingConfirmation = PendingDriverConfirmation(driverId, driver.displayName, kind)) }
            else -> activate(driverId)
        }
    }

    fun confirmPendingActivation() {
        val pending = _state.value.pendingConfirmation ?: return
        _state.update { it.copy(pendingConfirmation = null) }
        activate(pending.driverId)
    }

    fun cancelPendingActivation() = _state.update { it.copy(pendingConfirmation = null) }

    /** "Apply and test": select, then bring Vulkan up with the current sysmem toggle; roll back on failure. Mismatch never loads. */
    private fun activate(driverId: String) {
        val driver = _state.value.registry.find(driverId) ?: return message("Unknown driver $driverId")
        if (DriverBadgeKind.of(driver).isBlocked) return message("${driver.displayName} is blocked and is never loaded.")
        select(driverId)
        if (_state.value.registry.activeId != driverId) return
        val status = bridge.openVulkan(driverId, nativeLibDir, _state.value.registry.sysmemFallback)
        reportInitResult(driverId, status)
    }

    /** Result of `xe_turnip_open_vulkan` (native already rolled its own active driver back on failure). */
    fun reportInitResult(driverId: String, status: XeStatus) {
        if (status.isOk) {
            applyChange(_state.value.registry.onInitSuccess(driverId))
            message("Driver initialised: ${_state.value.registry.find(driverId)?.displayName ?: driverId}")
        } else {
            val updated = _state.value.registry.onInitFailure(driverId, status.name)
            _state.update { it.copy(registry = updated) }
            persist(updated)
            val to = updated.lastRollback?.toDriverId
            message("Driver failed (${status.name}); " + if (to != null) "rolled back to $to" else "no known-good driver to roll back to")
        }
    }

    fun rollback() {
        val change = _state.value.registry.manualRollback()
        if (change is DriverRegistry.Change.Updated) {
            val target = change.registry.activeId ?: return
            val status = bridge.selectActive(target)
            if (!status.isOk) return message("Rollback failed (${status.name})")
        }
        applyChange(change)
    }

    fun delete(driverId: String) {
        val status = bridge.delete(driverId)
        if (!status.isOk) return message("Could not delete driver (${status.name})")
        applyChange(_state.value.registry.delete(driverId))
    }

    /** Takes effect on the next `xe_turnip_open_vulkan` (TU_DEBUG is read at driver load, before any Vulkan call). */
    fun setSysmemFallback(enabled: Boolean) {
        val updated = _state.value.registry.withSysmemFallback(enabled)
        _state.update { it.copy(registry = updated) }
        persist(updated)
    }

    fun consumeMessage() = _state.update { it.copy(message = null) }

    private fun applyChange(change: DriverRegistry.Change) {
        when (change) {
            is DriverRegistry.Change.Updated -> {
                _state.update { it.copy(registry = change.registry) }
                persist(change.registry)
            }
            is DriverRegistry.Change.Rejected -> message(change.reason)
        }
    }

    private fun persist(r: DriverRegistry) {
        store.putString(KEY_ACTIVE, r.activeId)
        store.putString(KEY_LKG, r.lastKnownGoodId)
        store.putBoolean(KEY_SYSMEM, r.sysmemFallback)
    }

    private fun message(text: String) = _state.update { it.copy(message = text) }

    companion object {
        const val KEY_ACTIVE = "driver.activeId"
        const val KEY_LKG = "driver.lastKnownGoodId"
        const val KEY_SYSMEM = "driver.tuDebugSysmem"
    }
}
