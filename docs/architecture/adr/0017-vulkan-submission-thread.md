# ADR-0017: A Thread of Its Own for Vulkan Submission

- **Status:** Accepted (2026-12-27), off by default: no frame rate gain on the phone
- **Date:** 2026-12-27
- **Inputs:** patch P28 in [`third_party/patches/xenia/README.md`](../../../third_party/patches/xenia/README.md); two profiled runs, then five runs with and five without the thread, of the opening level of `4156084E` on a Galaxy Z Fold 7 with the device's own driver (Adreno 830, 0800.64.8).

## Context

1. `4156084E` runs at 30 FPS by design, so a frame has 33.3 ms, and a frame that misses it is shown a whole display refresh later.
2. The `GPU Commands` thread was busy for 28.0 and 21.9 ms per frame in the two runs, and 22% and 2% of the frames were late. It never waited for the graphics chip. The two runs measured different views (about 4300 and 3550 draws per frame), so they do not say what the load depends on.
3. 28% of that thread's samples (15,460 in the second run) are in `EndSubmission`: 20.6% replaying the deferred commands into the Vulkan command buffer, 3.1% resetting its pool, 1.5% submitting it. Only 0.3% are replays made at the swap, so nearly all of the replaying can overlap with the interpretation of the guest's next commands.

## Decision

1. With `vulkan_submission_thread = true`, `EndSubmission` hands the recorded commands to a `GPU Submission` thread, which resets the pool, replays and submits, in submission order. The default is `false`, which does the same work on the `GPU Commands` thread: the phone is limited by heat in this title, and the thread costs processor time without raising the frame rate.
2. The submission index advances when the submission is handed over. `vkQueueSubmit` needs exclusive access to the fence, so the completion timeline does not touch a fence, even to poll it, before the submission thread reports that submission.
3. Whatever needs submission order waits for the report: the swap, as the presenter then submits work using the guest output image, and the copy of a resolve to guest memory from a page fault.
4. At most 8 submissions are handed over at a time. The `GPU Commands` thread waits for the oldest beyond that.
5. The thread is a service thread for the thread bins (ADR-0014): on the slower cores until it fills one.

## Consequences

- A submission that fails is final and is handled as a lost device, because the `GPU Commands` thread has already gone on. Before, one that failed for a lack of memory was tried again with the next.
- Occlusion query results are copied through the deferred commands, as the actual command buffer belongs to the submission thread.
- The graphics chip's own work per frame (26.7 and 31.3 ms in the two runs) does not change, and it limits the frame rate next.
- The setting is worth measuring again once the processor load is lower, or on a device that stays cool.

## Alternatives considered

- **Replaying parts of a submission while it is still being recorded:** more overlap, but early uploads, late pipelines and descriptor writes all rely on the replay starting after the recording has ended, and only 0.3% of the samples would gain.
- **Letting the presenter wait instead of the swap:** the presenter's own fence for the image is submitted right after the swap and has to follow it in the queue.

## Verification

- The hand-over code and the completion timeline were compiled as they are against a fake device whose fences have unsynchronized state, and run under ThreadSanitizer and under AddressSanitizer with UndefinedBehaviorSanitizer: four cases, with and without the thread and with and without submissions failing from the 501st on, each of 6,000 submissions over three thread starts with random waits and a concurrent fault copy. No report. With decision 2 taken out, ThreadSanitizer reports the race at once.
- On the phone, the setting off and on in alternation, five runs each, about 40 s per run in the same level, each started after a wait of up to 90 s for the skin to fall below 40 °C (38 to 41 °C reached). Median and range over the runs:

  | | Off | On |
  |---|---|---|
  | Frames per second | 25.9 (21.5–26.3) | 24.7 (23.5–25.8) |
  | Late frames | 28% (20–59%) | 38% (22–47%) |
  | `GPU Commands` processor time per frame | 26.8 ms (23.8–28.1) | 24.2 ms (21.8–26.7) |
  | `GPU Submission` processor time per frame | none | 11.1 ms (10.0–12.2) |
  | Both threads together | 26.8 ms (23.8–28.1) | 35.5 ms (31.7–38.9) |
  | Graphics chip per frame | 31.4 ms (29.9–38.9) | 30.1 ms (28.2–30.4) |

  The frame rates overlap, so there is no measurable difference: three pairs favour off, two favour on. The processor time of both threads together does not overlap. The skin reached 42 to 45 °C in every run and the phone lowered the clock limits of the processor as far as 1.4 to 2.4 GHz on both sides.
- No Vulkan error, lost device or crash in the ten runs, and no visible fault in the screenshot of a run with the thread on.
