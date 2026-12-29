package com.xenia.fold7.drivers

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.xenia.fold7.core.KeyValueStore
import com.xenia.fold7.nativebridge.DriverBridge
import com.xenia.fold7.nativebridge.DriverInfo
import com.xenia.fold7.nativebridge.DriverStartup
import com.xenia.fold7.nativebridge.DriverVerifyStatus
import com.xenia.fold7.nativebridge.RuntimeLifecycle
import com.xenia.fold7.nativebridge.VulkanDriverProbe
import com.xenia.fold7.nativebridge.XeStatus
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import java.io.InputStream
import com.xenia.fold7.core.DisplayText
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

enum class RestartReason {
    /** The stored choice differs from the driver in use. */
    DriverChange,

    /** A custom driver was opened and then rejected: its library stays mapped in this process until a restart. */
    RejectedDriverMapped,
}

/** A selection waiting for the user's explicit OK because the driver is not Verified (ED lock 5, ADR-0013 decision 4.5). */
data class PendingDriverConfirmation(val driverId: String, val displayName: String, val kind: DriverBadgeKind, val sha256Hex: String = "")

data class DriverManagerUiState(
    val registry: DriverRegistry = DriverRegistry(),
    val manifestError: String? = null,
    val importInProgress: Boolean = false,
    /** Set when the user chose an unverified (or pending-pin) driver; the UI must show the confirmation dialog. */
    val pendingConfirmation: PendingDriverConfirmation? = null,
    /** One-shot human-readable result of the last action; UI shows it and calls [DriverManagerViewModel.consumeMessage]. */
    val message: String? = null,
    /** The driver this process started with (null = the device's own driver). A Vulkan loader is chosen once per process. */
    val sessionDriverId: String? = null,
    /** The stored choice for the next start (`driver.activeId`; null = the device's own driver). */
    val selectedDriverId: String? = null,
    /** The last start's probe, when one ran: the driver that actually answered. */
    val probe: VulkanDriverProbe? = null,
    /** Why the last custom driver did not load (`driver.lastFailure`), or null. */
    val lastFailure: String? = null,
    /** The "Restart now" dialog is open. */
    val restartPromptVisible: Boolean = false,
    /** Why the restart dialog is open. */
    val restartReason: RestartReason = RestartReason.DriverChange,
    /** Set when this start neither loaded nor checked the selected driver (a Vulkan loader already existed). */
    val notVerifiedReason: String? = null,
    /** The driver choice is still being written to disk; restarting now could lose it. */
    val savingSelection: Boolean = false,
) {
    /** The stored choice differs from the driver in use: it applies only after an app restart. */
    val needsRestart: Boolean get() = selectedDriverId != sessionDriverId

    /** "Turnip active" only when the driver itself reported `VK_DRIVER_ID_MESA_TURNIP` (18). */
    val turnipActive: Boolean get() = probe?.turnipActive == true

    /** ADR-0013 decision 2.6: the named reason, and that the device's own driver stays in use. */
    val fallbackMessage: String?
        get() = lastFailure?.let {
            // The crash-guard text already says which driver is in use.
            if (it.startsWith(RuntimeLifecycle.CRASH_GUARD_PREFIX)) it else "Driver not loaded ($it); the device's own Vulkan driver stays in use"
        }
}

class DriverManagerViewModel(
    private val bridge: DriverBridge,
    private val manifestProvider: ManifestProvider,
    private val store: KeyValueStore,
    private val ioDispatcher: CoroutineDispatcher = Dispatchers.IO,
    private val bundledAssets: BundledDriverAssets = BundledDriverAssets.None,
    /** The runtime's last error text: after a refused delete or import it says why. */
    private val lastError: () -> String = { "" },
    /** [RuntimeLifecycle.driverStartup]: what this process's start did with the selected driver. */
    driverStartup: StateFlow<DriverStartup?> = MutableStateFlow(null),
    /** Diagnostics that are not shown to the user (Logcat in the app). */
    private val log: (String) -> Unit = {},
) : ViewModel() {
    private val manifestJson: String = runCatching { manifestProvider.readJson() }.getOrDefault("")
    private val manifestResult = if (manifestJson.isEmpty()) {
        ManifestParseResult.Failure("driver manifest asset missing")
    } else {
        DriverManifestParser.parse(manifestJson)
    }
    private val manifest: DriverManifest? = (manifestResult as? ManifestParseResult.Success)?.manifest

    private val _state = MutableStateFlow(DriverManagerUiState(sessionDriverId = store.getString(KEY_ACTIVE)))
    val state: StateFlow<DriverManagerUiState> = _state.asStateFlow()

    /** Pinned bundled drivers whose packaged bytes failed the pin; replaced wholesale, read from refresh(). */
    @Volatile
    private var provisionFailures: Map<String, BundledProvision.DigestMismatch> = emptyMap()

    init {
        refresh()
        provisionBundled()
        viewModelScope.launch { driverStartup.filterNotNull().collect(::onDriverStartup) }
    }

    /**
     * Hashes each pinned bundled ZIP and imports it into native with the pin as the expected SHA-256, off the main thread.
     * The result is visible through [refresh]: a driver is Verified only because native itself hashed the same packaged bytes
     * and agreed with the pin. A digest mismatch is listed as Mismatch (blocked); a missing asset or native failure is
     * reported once as a message and the driver is simply not listed (it cannot be selected). Nothing is selected for the
     * user: the device's own driver stays the default until they choose a driver.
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
                        bridge.importPinnedZip(fd, k.zipSha256)
                    } catch (e: LinkageError) {
                        notes += "Native driver loader is not available in this build"
                        continue
                    }
                    if (!result.status.isOk || result.info?.status != DriverVerifyStatus.Verified) {
                        val why = refusalReason(result.status, pinned = true).let { if (it.isBlank()) "" else ": $it" }
                        notes += "Bundled driver ${k.driverId} was not accepted by native (${result.status.name})$why"
                    }
                }
                provisionFailures = failures
                notes
            }
            refresh()
            problems.firstOrNull()?.let(::message)
        }
    }

    /**
     * Rebuilds the list from native (authoritative) plus bundled manifest entries, restoring persisted pointers.
     * A native row whose digest equals a pinned manifest digest *and* that native verified is the bundled driver: it takes the
     * manifest's display name and Mesa commit and is flagged bundled (it cannot be deleted). Verified is never synthesized here,
     * and a row native verified against any other digest (a SHA-256 the user typed) is shown as Unverified: only the manifest
     * pin makes a driver Verified.
     */
    fun refresh() {
        val known = manifest?.knownGoodDrivers.orEmpty()
        val native = bridge.list().map { n ->
            val k = manifest?.findBySha(n.sha256Hex)
            when {
                n.status == DriverVerifyStatus.Verified && k != null ->
                    n.copy(displayName = k.displayName, mesaCommit = k.mesaMinCommit, isBundled = true)
                n.status == DriverVerifyStatus.Verified ->
                    n.copy(displayName = DisplayText.clean(n.displayName), status = DriverVerifyStatus.Unverified)
                else -> n.copy(displayName = DisplayText.clean(n.displayName))
            }
        }
        val bundled = known
            .filter { k -> native.none { it.driverId == k.driverId || (k.hasPinnedSha && Sha256.matches(it.sha256Hex, k.zipSha256)) } }
            .mapNotNull { k ->
                when {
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
                registry = restored.copy(lastRollback = it.registry.lastRollback),
                manifestError = (manifestResult as? ManifestParseResult.Failure)?.reason,
                selectedDriverId = store.getString(KEY_ACTIVE),
                probe = store.getString(KEY_LAST_PROBE)?.let(VulkanDriverProbe::parse),
                lastFailure = store.getString(KEY_LAST_FAILURE)?.let(DisplayText::clean),
            )
        }
    }

    /** The start-up sequence finished: it may have rolled the selection back, so re-read it, and record what ran. */
    private fun onDriverStartup(outcome: DriverStartup) {
        _state.update {
            it.copy(
                sessionDriverId = (outcome as? DriverStartup.Loaded)?.driverId,
                notVerifiedReason = (outcome as? DriverStartup.NotVerified)?.reason,
            )
        }
        refresh()
        when (outcome) {
            is DriverStartup.Loaded -> {
                if (_state.value.registry.find(outcome.driverId) != null) applyChange(_state.value.registry.onInitSuccess(outcome.driverId))
            }
            is DriverStartup.Failed -> _state.update {
                it.copy(
                    registry = it.registry.onInitFailure(outcome.driverId, outcome.reason),
                    restartPromptVisible = it.restartPromptVisible || outcome.driverMapped,
                    restartReason = if (outcome.driverMapped) RestartReason.RejectedDriverMapped else it.restartReason,
                )
            }
            is DriverStartup.CrashGuard ->
                _state.update { it.copy(registry = it.registry.onInitFailure(outcome.driverId, outcome.reason)) }
            is DriverStartup.NotVerified, DriverStartup.DeviceDriver -> Unit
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
        val name = DisplayText.clean(source.displayName)
        val sha = try {
            source.openStream().use { Sha256.hexOf(it) }
        } catch (e: java.io.IOException) {
            return "Could not read $name: ${e.message}"
        }
        val verdict = DriverVerifier.classify(sha, m, expectedSha256 = expected)
        if (verdict.status == DriverVerifyStatus.Mismatch) {
            // Blocked before any native call: no fd is opened, nothing is extracted.
            return "Blocked $name: ${verdict.reason}"
        }
        val shape = try {
            source.openStream().use(DriverVerifier::singleLibraryProblem)
        } catch (e: java.io.IOException) {
            null // the preview is advisory; native checks the package again
        }
        if (shape != null) return "Blocked $name: $shape"
        val fd = try {
            source.openDetachedFd()
        } catch (e: java.io.IOException) {
            return "Could not open $name: ${e.message}"
        }
        val result = try {
            // Always the unpinned import: only provisioning of the packaged asset is pinned. Native checks the digest for
            // integrity: the user's expected value, or the manifest pin when the ZIP is the known-good one.
            bridge.importZip(fd, expected ?: m.findBySha(sha)?.zipSha256.orEmpty())
        } catch (e: LinkageError) {
            return "Native driver loader is not available in this build"
        }
        val info = result.info
        if (!result.status.isOk || info == null) return importRejection(result.status, name)
        // Native owns the authoritative digest; blank means it did not compute one (fake bridge).
        val nativeSha = info.sha256Hex.takeIf { it.isNotBlank() }
        val shaDisagrees = nativeSha != null && !Sha256.matches(nativeSha, sha)
        val status = when {
            shaDisagrees -> DriverVerifyStatus.Mismatch
            // A typed SHA-256 only proves the download is intact, not that the driver is trustworthy.
            m.findBySha(sha) == null -> maxOf(DriverVerifyStatus.Unverified, verdict.status, info.status)
            else -> maxOf(verdict.status, info.status) // stricter wins: Verified < Unverified < Mismatch
        }
        val finalInfo = info.copy(displayName = DisplayText.clean(info.displayName), sha256Hex = sha, status = status)
        var text: String? = null
        _state.update { s ->
            when (val c = s.registry.add(finalInfo)) {
                is DriverRegistry.Change.Updated -> s.copy(registry = c.registry).also {
                    text = "Imported ${finalInfo.displayName} (${status.name}). It is not in use yet: choose Use to select it."
                }
                is DriverRegistry.Change.Rejected -> s.also { text = c.reason }
            }
        }
        return text
    }

    private fun importRejection(status: XeStatus, name: String): String =
        "Import rejected (${status.name}) for $name" + refusalReason(status, pinned = false).let { if (it.isBlank()) "" else ": $it" }

    /** Native's own reason (`lastError`) when it gave one, else what [status] means for an import. */
    private fun refusalReason(status: XeStatus, pinned: Boolean): String = DisplayText.clean(lastError()).ifBlank {
        when (status) {
            XeStatus.DRIVER_SHA_MISMATCH ->
                if (pinned) PINNED_SHA_MISMATCH_REASON else "the package does not match the expected SHA-256"
            XeStatus.DRIVER_ELF_INVALID -> ELF_INVALID_REASON
            XeStatus.DRIVER_ZIP_UNSAFE -> ZIP_UNSAFE_REASON
            XeStatus.INVALID_ARG -> "a different package is already installed under the same driver id; delete it first"
            else -> ""
        }
    }

    /** Stores [driverId] as the driver for the next start and mirrors it into native; never loads anything. */
    fun select(driverId: String) {
        val status = bridge.selectActive(driverId)
        if (!status.isOk) return message("Could not select driver (${status.name})")
        applyChange(_state.value.registry.select(driverId))
    }

    /**
     * The only way the UI selects a driver. Verified drivers are chosen immediately; Unverified and pending-pin drivers
     * open the confirmation dialog first ([confirmPendingActivation] continues); Mismatch is blocked and never reaches
     * native. A pending-pin bundled driver is never reported as Verified (see [DriverBadgeKind.of]). Only a digest pinned in
     * the manifest skips the dialog; whatever the row says, anything else is confirmed as Unverified.
     */
    fun requestActivate(driverId: String) {
        val driver = _state.value.registry.find(driverId) ?: return message("Unknown driver $driverId")
        val pinned = manifest?.findBySha(driver.sha256Hex) != null
        val kind = DriverBadgeKind.of(driver).let { if (it == DriverBadgeKind.Verified && !pinned) DriverBadgeKind.Unverified else it }
        when {
            kind.isBlocked -> message("${driver.displayName} is blocked: its SHA-256 does not match, so it is never loaded.")
            kind.requiresConfirmation -> _state.update {
                it.copy(pendingConfirmation = PendingDriverConfirmation(driverId, driver.displayName, kind, driver.sha256Hex))
            }
            else -> activate(driverId)
        }
    }

    fun confirmPendingActivation() {
        val pending = _state.value.pendingConfirmation ?: return
        _state.update { it.copy(pendingConfirmation = null) }
        activate(pending.driverId)
    }

    fun cancelPendingActivation() = _state.update { it.copy(pendingConfirmation = null) }

    /**
     * "Use (restarts the app)": stores the choice and offers the restart. A Vulkan loader cannot be swapped once used, so the
     * driver is opened only by the next process's start-up sequence, never here. Mismatch never gets this far.
     */
    private fun activate(driverId: String) {
        val driver = _state.value.registry.find(driverId) ?: return message("Unknown driver $driverId")
        if (DriverBadgeKind.of(driver).isBlocked) return message("${driver.displayName} is blocked and is never loaded.")
        val status = bridge.selectActive(driverId)
        if (!status.isOk) return message("Could not select driver (${status.name})")
        applyChange(_state.value.registry.select(driverId), promptRestart = true)
    }

    /** The "Device driver" entry: clears the selection, so the next start uses the device's own Vulkan driver. */
    fun selectDeviceDriver() {
        if (_state.value.selectedDriverId == null) return
        applyChange(DriverRegistry.Change.Updated(_state.value.registry.copy(activeId = null)), promptRestart = true)
    }

    fun dismissRestartPrompt() = _state.update { it.copy(restartPromptVisible = false, restartReason = RestartReason.DriverChange) }

    fun rollback() {
        val change = _state.value.registry.manualRollback()
        if (change is DriverRegistry.Change.Updated) {
            val target = change.registry.activeId ?: return
            val status = bridge.selectActive(target)
            if (!status.isOk) return message("Rollback failed (${status.name})")
        }
        applyChange(change, promptRestart = true)
    }

    fun delete(driverId: String) {
        val status = bridge.delete(driverId)
        if (!status.isOk) {
            val why = lastError().takeIf { it.isNotBlank() }?.let { ": $it" }.orEmpty()
            return message("Could not delete driver (${status.name})$why")
        }
        applyChange(_state.value.registry.delete(driverId))
    }

    /** Takes effect at the next start (TU_DEBUG is read at driver load, before any Vulkan call). */
    fun setSysmemFallback(enabled: Boolean) {
        val updated = _state.value.registry.withSysmemFallback(enabled)
        _state.update { it.copy(registry = updated) }
        persist(updated)
    }

    fun consumeMessage() = _state.update { it.copy(message = null) }

    /** With [promptRestart], the restart dialog opens once the choice is on disk, and only if it differs from the driver in use. */
    private fun applyChange(change: DriverRegistry.Change, promptRestart: Boolean = false) {
        when (change) {
            is DriverRegistry.Change.Updated -> {
                _state.update { it.copy(registry = change.registry, selectedDriverId = change.registry.activeId) }
                persist(change.registry, promptRestart)
            }
            is DriverRegistry.Change.Rejected -> message(change.reason)
        }
    }

    private val activeWrite = Mutex()
    private var writesInFlight = 0

    /**
     * `driver.activeId` is committed (not applied) off the main thread, because "Restart now" kills the process and an
     * asynchronous write could be lost; [DriverManagerUiState.savingSelection] holds the restart buttons until it lands.
     */
    private fun persist(r: DriverRegistry, promptRestart: Boolean = false) {
        store.putString(KEY_LKG, r.lastKnownGoodId)
        store.putBoolean(KEY_SYSMEM, r.sysmemFallback)
        writesInFlight++
        _state.update { it.copy(savingSelection = true) }
        viewModelScope.launch {
            val saved = withContext(ioDispatcher) {
                // The newest choice, not this call's: writes queued behind the lock may finish in any order.
                activeWrite.withLock { store.putStringNow(KEY_ACTIVE, _state.value.registry.activeId) }
            }
            writesInFlight--
            if (!saved) log("Could not commit $KEY_ACTIVE=${r.activeId}")
            _state.update {
                it.copy(
                    savingSelection = writesInFlight > 0,
                    message = if (saved) it.message else SAVE_FAILED_MESSAGE,
                    restartPromptVisible = if (promptRestart && saved) it.needsRestart else it.restartPromptVisible,
                    restartReason = if (promptRestart && saved) RestartReason.DriverChange else it.restartReason,
                )
            }
        }
    }

    private fun message(text: String) = _state.update { it.copy(message = text) }

    companion object {
        /** The driver to use at the next start; empty or absent means the device's own driver. */
        const val KEY_ACTIVE = "driver.activeId"
        const val KEY_LKG = "driver.lastKnownGoodId"
        const val KEY_SYSMEM = "driver.tuDebugSysmem"

        /** Set while a start opens and probes [KEY_ACTIVE]; still set at the next start means that start crashed. */
        const val KEY_PENDING = "driver.pendingId"

        /** Why the last custom driver did not load. */
        const val KEY_LAST_FAILURE = "driver.lastFailure"

        /** The last successful (or driver-reporting) probe JSON. */
        const val KEY_LAST_PROBE = "driver.lastProbe"

        const val PINNED_SHA_MISMATCH_REASON = "the package is not one this app's driver manifest pins"
        const val ELF_INVALID_REASON =
            "the driver library failed the loader's checks (for example its stack marker, PT_GNU_STACK, is missing or executable)"
        const val ZIP_UNSAFE_REASON =
            "the ZIP is unsafe (for example two entries whose names differ only in case, or more than one end-of-central-directory record)"

        const val SAVE_FAILED_MESSAGE = "Could not save your driver choice, so it would be lost on restart. Try again."
    }
}
