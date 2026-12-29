static inline float4 gaussianAlong(texture2d<float> source, float2 uv, float2 step, float sigma)
{
    constexpr sampler linear(address::clamp_to_zero, filter::linear);
    if (sigma <= 0.0f) {
        return source.sample(linear, uv);
    }
    int radius = int(ceil(sigma * 3.0f));
    float4 sum = float4(0.0f);
    float weights = 0.0f;
    for (int i = -radius; i <= radius; i++) {
        float w = exp(-0.5f * float(i * i) / (sigma * sigma));
        sum += source.sample(linear, uv + step * float(i)) * w;
        weights += w;
    }
    return sum / max(weights, 1e-6f);
}

fragment float4 blurFragment(FullscreenOut in            [[stage_in]],
                             texture2d<float> source     [[texture(0)]],
                             constant float2 &step       [[buffer(0)]],
                             constant float  &sigma      [[buffer(1)]])
{
    return gaussianAlong(source, in.uv, step, sigma);
}

fragment float4 straightFragment(FullscreenOut in            [[stage_in]],
                                 texture2d<float> source     [[texture(0)]],
                                 constant float2 &step       [[buffer(0)]],
                                 constant float  &sigma      [[buffer(1)]])
{
    float4 premultiplied = gaussianAlong(source, in.uv, step, sigma);
    float alpha = premultiplied.a;
    float3 straight = alpha > 0.0f ? premultiplied.rgb / alpha : float3(0.0f);
    return float4(straight, alpha);
}
