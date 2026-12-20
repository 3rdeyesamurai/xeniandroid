# Per-Game Configuration Profiles (Xenia Fold 7 APK)

- **Precedence:** user override > per-game profile > base `../xenia-canary.config.toml`.
- **Schema:** Validated against `docs/architecture/contracts/config.schema.json`.
- **Non-Negotiable Fold 7 / Adreno 830 Invariants:**
  - `CPU.writable_executable_memory = false` (strict W^X, EC-3, Patch P3)
  - `GPU.gpu = "vulkan"` and `GPU.vulkan_dynamic_rendering = true` (FBO-only path in `xenia-edge`; legacy `render_target_path_vulkan` cvar was removed upstream)
  - `GPU.shared_memory_zero_copy = false` and `GPU.enable_host_buffer = false` (Patch P9)
  - `GPU.vulkan_mid_frame_submission_draws = 1300` in base config (Patch P7)
  - `APU.apu = "android"` (native AAudio/Oboe only, NG-4, Patch P8)

## Shipped Profiles (All `provisional = true` Pending On-Device Fold 7 Sideload)

| Title ID | File | Game | Status |
|---|---|---|---|
| `544307D5` | `544307D5.toml` | Ninja Gaiden 2 | Priority target (M4/G-8), unverified on device |
| `4D5307F1` | `4D5307F1.toml` | Fable II | Priority target (G-8/OQ-7), unverified on device |
| `4D530910` | `4D530910.toml` | Forza Motorsport 4 | Provisional template (OQ-14: confirm user variant) |
| `4D5307D5` | `4D5307D5.toml` | Gears of War | Provisional template (OQ-14: confirm user variant) |
| `45410968` | `45410968.toml` | Crysis | Provisional template (OQ-14: confirm user variant) |
| `4D53085B` | `4D53085B.toml` | Halo: Reach | Provisional template (OQ-14: confirm user variant) |
