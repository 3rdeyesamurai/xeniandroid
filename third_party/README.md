# Third-Party Upstream Pins

All external C/C++ dependencies are pinned by exact commit/tag per `docs/architecture/toolchain-matrix.md`:

| Dependency | Upstream | Locked Pin | Status |
|---|---|---|---|
| **Xenia Edge** | `has207/xenia-edge` (`edge`) | `8f8d7a3c70a388715e58161fdddbc98f921d0b8a` | Fetched and patched, not vendored: clone the pin, apply the numbered patch queue `third_party/patches/xenia/` (its `README.md` lists the patches and the resulting tree hash) and pass the checkout to Gradle with `-PxeniaUpstreamDir=<path>` (`-PxeniaUpstreamBuildDir=<path>` reuses a build tree). Without it the library builds with the stub host. Build steps: the root `README.md`. Compile spike: `docs/spikes/m0.1-compile-spike.md`. |
| **libadrenotools** | `bylaws/libadrenotools` | `8fae8ce254dfc1344527e05301e43f37dea2df80` (+ `liblinkernsbypass @ aa3975893d83ef1bc84c321ec60c65fbf1287887`) | **Not vendored; not in the tree.** `turnip_loader` implements its own sealed-`memfd` + `android_dlopen_ext` + `sphal` namespace load instead (see `docs/LESSONS-LEARNED-v0.1.md`). The bundled Turnip package needs a hooked system loader, so it cannot be used and the device's own Vulkan driver stays in use (`docs/architecture/adr/0011-emulator-host-and-vulkan-loader-baseline.md`). |
| **Google Oboe** | `google/oboe` | `1.9.3` | Not used: audio output is AAudio through `audio_pipeline` and the host's `RustAudioDriver`. |
| **Mesa Turnip A8xx** | Mesa >= `901c006e67bd5e467071c3643a95a618215b1020` | Pinned bundled ZIP `turnip-a8xx-v26.0.0-rc08` (`zip_sha256` `27e400a39cae06ac22695d74b837449868f712c679662c5793776bd575eca3bd`, `sha256_status: "pinned"`; upstream `K11MCH1/AdrenoToolsDrivers` tag `v26.0.0-rc08`) | Shipped in `app/src/main/assets/drivers/` with `driver-manifest.json`. |
