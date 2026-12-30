#include <metal_stdlib>
using namespace metal;

struct LightPoint {
    float4 clip [[position]];
    float2 uv;
};

vertex LightPoint fullscreenVertex(uint corner [[vertex_id]]) {
    float2 uv = float2(corner & 1u, corner >> 1u);
    float2 xy = fma(uv, float2(2, -2), float2(-1, 1));
    return {float4(xy, 0, 1), uv};
}

float feather(float distance, float range) {
    return 1.0f - smoothstep(0.0f, max(range, 1e-6f), distance);
}

float4 lightPixel(float3 tint, float opacity) {
    float a = saturate(opacity);
    return float4(saturate(tint) * a, a);
}
