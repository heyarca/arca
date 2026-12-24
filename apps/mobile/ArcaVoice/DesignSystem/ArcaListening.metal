#include <metal_stdlib>
using namespace metal;

/// Lifts and spreads the character's two ears; the head and body stay put.
/// `inset` is the empty border around the picture that the ears may grow into.
/// `perk` runs from 0 (at rest) to 1, `twitch` turns one ear a little.
[[ stitchable ]] float2 arcaPerk(float2 position, float2 size, float inset, float perk, float twitch) {
    float2 p = (position - inset) / size;
    // 0 at the ears' base, 1 at their tips.
    float ear = 1 - smoothstep(0.04, 0.34, p.y);
    float side = smoothstep(0.42, 0.62, p.x) * 2 - 1;
    float2 shift = float2(side * 0.030 * perk + 0.028 * twitch * step(0, side), -0.055 * perk);
    return (p - shift * ear) * size + inset;
}
