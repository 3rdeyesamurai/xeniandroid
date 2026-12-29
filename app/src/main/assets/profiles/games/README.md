# Per-Title Profiles (Xenia Fold 7 APK)

- **Precedence:** user override > per-title profile > base `../xenia-canary.config.toml`.
- **Naming:** a preset is `<TITLEID>.toml`, where the title ID is exactly 8 uppercase hexadecimal digits (`4D5307D5.toml`); a file with any other name is not installed.
- **Delivery:** the base profile text is passed to the host at launch, which writes it to `<filesDir>/xenia/xenia-edge.config.toml`. Before each launch the app copies every file here to `<filesDir>/xenia/config/<TITLEID>.config.toml`, **only when that file does not exist yet**, so edits made to the installed copy survive. Upstream's own config loader (`config::LoadGameConfigForFile`) reads that file when the title with that ID starts; the app has no TOML parser of its own.
- **Keys:** a Xenia cvar goes in the `[Category]` table of its upstream `DEFINE_*` category; any other key is silently ignored. `tools/data-pipeline/src/xenia_data/config/cvars.py` lists every allowed key with its upstream definition, and `contracts/config.schema.json` is generated from it (`xenia-config write-schema`). `xenia-config validate-pack` rejects unknown keys and keys in the wrong table.
- **Invariants checked by the validator:**
  - `Memory.writable_executable_memory = false` (strict W^X, EC-3, Patch P3)
  - `GPU.shared_memory_zero_copy = false` and `GPU.enable_host_buffer = false` (Patch P9)
  - `Config.defaults_date` is in the base profile, so Xenia does not replace its values with newer defaults
  - `Vulkan.vulkan_dynamic_rendering = true`
  - `Vulkan.vulkan_mid_frame_submission_draws` is a multiple of 16 (the check only runs at such draw counts); the base value is 1312
- **Not profile keys:** `gpu`, `apu` and `hid` select backends in code the Android build does not use; the host always uses Vulkan, the Rust audio path and its own input driver.

## Shipped Profiles (unverified on device)

| Title ID | File | Game |
|---|---|---|
| `544307D5` | `544307D5.toml` | Ninja Gaiden 2 |
| `4D5307F1` | `4D5307F1.toml` | Fable II |
| `4D530910` | `4D530910.toml` | Forza Motorsport 4 |
| `4D5307D5` | `4D5307D5.toml` | Gears of War |
| `45410968` | `45410968.toml` | Crysis |
| `4D53085B` | `4D53085B.toml` | Halo: Reach |
| `4156084E` | `4156084E.toml` | Prototype |
| `454108EF` | `454108EF.toml` | Bulletstorm |
| `415607DE` | `415607DE.toml` | Wolfenstein |
| `41560816` | `41560816.toml` | X-Men Origins: Wolverine |
| `454108E6` | `454108E6.toml` | Skate 3 |
