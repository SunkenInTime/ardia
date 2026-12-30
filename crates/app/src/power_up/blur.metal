float4 convolve(texture2d<float> image, float2 uv, float2 axis, float spread) {
    constexpr sampler pixels(coord::normalized, address::clamp_to_zero, filter::linear);
    float4 sum = image.sample(pixels, uv);
    if (spread <= 0.0f || all(axis == 0.0f)) return sum;

    float mass = 1.0f;
    int support = int(ceil(3.0f * spread));
    for (int tap = 1; tap <= support; ++tap) {
        float x = float(tap) / spread;
        float weight = exp(-0.5f * x * x);
        float2 delta = axis * float(tap);
        float4 pair = image.sample(pixels, uv + delta) + image.sample(pixels, uv - delta);
        sum += pair * weight;
        mass += 2.0f * weight;
    }
    return sum / mass;
}

fragment float4 blurFragment(LightPoint point [[stage_in]],
                             texture2d<float> image [[texture(0)]],
                             constant float2 &axis [[buffer(0)]],
                             constant float &spread [[buffer(1)]]) {
    return convolve(image, point.uv, axis, spread);
}

fragment float4 straightFragment(LightPoint point [[stage_in]],
                                 texture2d<float> image [[texture(0)]],
                                 constant float2 &axis [[buffer(0)]],
                                 constant float &spread [[buffer(1)]]) {
    float4 pixel = convolve(image, point.uv, axis, spread);
    float3 rgb = pixel.a > 1e-5f ? saturate(pixel.rgb / pixel.a) : float3(0.0f);
    return float4(rgb, saturate(pixel.a));
}
