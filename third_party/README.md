# Third-Party Upstream Pins (M0)

All external C/C++ dependencies are pinned by exact commit/tag per `docs/architecture/toolchain-matrix.md`:

| Dependency | Upstream | Locked Pin | Status |
|---|---|---|---|
| **Xenia Edge** | `has207/xenia-edge` (`edge`) | `8f8d7a3c70a388715e58161fdddbc98f921d0b8a` | M0.1 NDK r29 compile spike PASSED (`docs/spikes/m0.1-compile-spike.md`). Local mirror cached at `/workspace/projects/xenia-fold7-apk/upstream-cache/xenia-edge` (not committed as a 1 GiB blob in git; pass `-DXENIA_UPSTREAM_DIR=...` when enabling `-DXENIA_LINK_UPSTREAM=ON`). |
| **libadrenotools** | `bylaws/libadrenotools` | `8fae8ce254dfc1344527e05301e43f37dea2df80` (+ `liblinkernsbypass @ aa3975893d83ef1bc84c321ec60c65fbf1287887`) | Wired in M3 (`turnip_loader`). |
| **Google Oboe** | `google/oboe` | `1.9.3` | Wired in M1/M4 (`audio_pipeline`). |
| **Mesa Turnip A8xx** | Mesa >= `901c006e67bd5e467071c3643a95a618215b1020` | `PENDING_M0_ARTIFACT_PIN` | Bundled ZIP + SHA-256 manifest in M3/M5. |
