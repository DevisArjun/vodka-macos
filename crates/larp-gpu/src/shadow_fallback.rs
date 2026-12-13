// These three passes reproduced Metal hangs and page faults in the
// larp-macos split tests (docs/macos.md §7.1). Keep all other DXR work.
// Shared by the Mac shader build and the replacement loader.
pub const SHADOW_PASSES: [&str; 3] = [
    "0873f80dd84a3c5c", // RaytraceShadows_Mixed
    "51ada146938b49a2", // RaytraceShadows_Shared
    "32ed072b9f845048", // LaserLightShadowRaytracing
];
