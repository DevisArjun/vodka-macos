# What VODKA needs on Apple silicon

The performance target is 30 game frames/s at Series S settings with hardware
ray tracing, plus one interpolated frame between consecutive game frames.
That gives 33.33 ms per game frame and 16.67 ms between displayed frames.
Game cadence, internal pixel resolution and output cadence are separate measurements.

## Reference checkouts compared on 2026-12-12

| Checkout and revision | How graphics reach Metal | What carries over |
| --- | --- | --- |
| larp-macos c97f36cc | Rosetta, Wine, D3D12 through D3DMetal. MetalFX via GPTK's NGX bridge. | Closest match to VODKA. Adapt loader rewrites, Darwin device selection, separate command submissions, dedicated acceleration structure storage, and direct interpolation through NGX. See its docs/macos.md sections 4.11, 4.12 and 4.22–4.24. |
| nnmrts/macbox-gdk, now nnmrts/candice b1dffb2 | Wine with a native Metal bridge and a native MetalFX interpolator. Hardware acceleration structure builds are opt-in. | Compare motion and depth selection, feature reuse across viewport changes, resource lifetime and residency. Check membership before removing a Metal allocation on macOS 27. VODKA delegates that residency API to D3DMetal. |
| srt54558/macbox-gdk c93319a | Native bridge, with an alternative ARM64 Wine path. Hardware structure building and hardware shader queries have separate switches. | Verify both builds and ray queries. Compare its Series S 1600×900 preset on 37–48 GiB machines and typed-buffer barriers. Its automatic motion detection and UI masking are fallback options when no FidelityFX dispatch is available. |

The two native ports have useful examples in tools/macos/run.sh,
tools/macos/metal-bridge-submit.sh and crates/gdk-gpu/src/metal/rt.rs.
Their environment variables and native shaders have no effect in VODKA.
Their default presets also do not establish performance with hardware RT.
The larp-macos interpolation comparison at 3840×2160 from 1280×720 reports
18.4–18.5 game frames/s with MetalFX and artifacts on fast turns. That is
a different workload and machine from this target.

## Is a native renderer worth the cost?

The local Capri README reports a saved-view comparison on a 48 GB M5 Pro
with 720p input and 1080p output. Its native ARM64 Metal build fdf199b
reported 23.50 base FPS and 47.10 shown with full RT. The srt54558 MacBox
run reported 28.75 base FPS with RT disabled. Those runs used different
RT paths. Neither establishes a speedup for VODKA or 30 FPS with RT.

Keep D3DMetal as the baseline. Compare the same save and camera path at
fixed render resolution with and without interpolation. If CPU command
encoding or D3DMetal synchronization is on the critical path, prototype
one representative pass in a native bridge and include the cost of sharing
textures and fences. If RT or pixel processing dominates GPU time, first
measure render scale and individual pass costs. A bridge alone leaves that
work in place.

## Acceptance checks in order

1. Verify the signed Wine loader, Rosetta instruction handling, build-specific
   title hooks, native shader compiler, D3DMetal device and translated shaders.
2. Reach a visible scene with moving geometry, correct depth, streaming,
   input and HUD. Test a save reload. Check for dropped draws, memory
   pressure, shader errors, fence stalls and GPU faults.
3. Check a nonempty TLAS, recorded builds and ray query dispatches in the
   same scene. Compare reflections and shadows with the empty-TLAS control
   (`LARP_RT=off`). Use a Metal capture to confirm hardware execution.
4. Compare a repeatable camera turn with `LARP_FRAME_GENERATION=off` and
   `2x`. Look for a distinct intermediate image with the HUD composited
   once, correct reset after a cut and no doubled edges or black frames.
5. Measure a warm gameplay interval of at least 60 seconds at a fixed
   resolution. Report render and successful present counts, generated
   frames, frame-time percentiles, working set and faults. Verify scan-out
   and pacing in Metal System Trace. Exclude loading screens and menus.
   Keep hardware RT enabled for both measurements. Test native resolution
   and record any upscaling separately.
