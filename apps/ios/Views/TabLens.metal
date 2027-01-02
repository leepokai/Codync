#include <metal_stdlib>
#include <SwiftUI/SwiftUI_Metal.h>
using namespace metal;

/// Distance to the edge of a capsule around 0, negative inside.
static float capsuleEdge(float2 p, float2 size) {
    float radius = size.y / 2;
    p.x = max(abs(p.x) - (size.x / 2 - radius), 0.0);
    return length(p) - radius;
}

/// The row of tabs under a finger (`TabRow`): inside the capsule around `middle` what is drawn is a little larger, and bent
/// along the capsule's edge, blue more than red, as glass does it. `strength` is 0 without a finger.
[[ stitchable ]] half4 tabLens(float2 position, SwiftUI::Layer layer, float2 middle, float2 size, float strength) {
    float2 p = position - middle;
    float edge = capsuleEdge(p, size);
    if (strength < 0.01 || edge > 0) return layer.sample(position);
    float2 right = float2(0.5, 0), down = float2(0, 0.5);
    float2 outward = normalize(float2(capsuleEdge(p + right, size) - capsuleEdge(p - right, size),
                                      capsuleEdge(p + down, size) - capsuleEdge(p - down, size)) + 1e-5);
    // 1 at the edge, 0 from 13 points in.
    float near = clamp(1 + edge / 13.0, 0.0, 1.0);
    float2 bend = outward * float2(1, 0.4) * near * near * 15.0 * strength;
    float2 larger = middle + p / (1 + 0.07 * strength);
    half4 color = 0;
    half3 sum = 0;
    // Seven steps from red to blue.
    for (int i = -3; i <= 3; i++) {
        float step = i / 3.0;
        half3 share = half3(max(0.0, 1 - abs(step + 0.67) * 1.2), max(0.0, 1 - abs(step) * 1.2), max(0.0, 1 - abs(step - 0.67) * 1.2));
        half4 one = layer.sample(larger - bend * (1 + 0.13 * step));
        color.rgb += one.rgb * share;
        color.a = max(color.a, one.a);
        sum += share;
    }
    color.rgb /= sum;
    return color;
}
