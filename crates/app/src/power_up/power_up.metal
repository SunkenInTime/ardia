float3 displayColor(float3 lab) {
    float3 roots = lab.x + lab.y * float3(0.39633778f, -0.10556135f, -0.08948418f)
                         + lab.z * float3(0.21580376f, -0.06385417f, -1.29148555f);
    float3 lms = roots * roots * roots;
    float3 rgb = saturate(float3(
        dot(lms, float3(4.07674166f, -3.30771159f, 0.23096993f)),
        dot(lms, float3(-1.26843800f, 2.60975740f, -0.34131940f)),
        dot(lms, float3(-0.00419609f, -0.70341861f, 1.70761470f))));
    float3 encoded = 1.055f * pow(rgb, float3(1.0f / 2.4f)) - 0.055f;
    return select(encoded, rgb * 12.92f, rgb <= 0.0031308f);
}

float4 rampColor(constant float4 *stops, int last, float location) {
    float cursor = saturate(location) * float(last);
    int slot = int(cursor);
    float weight = smoothstep(0.0f, 1.0f, fract(cursor));
    return mix(stops[slot], stops[min(last, slot + 1)], weight);
}

float4 sheetColor(constant float4 *stops, int last, float lateral, float depth, float phase) {
    float lag = 0.025f * (float(lateral < 0.3f) + float(lateral < 0.1f));
    float age = saturate(phase - lag);
    float halfAge = min(age, 1.0f - age);
    float travel = 8.0f * (halfAge * halfAge) * (halfAge * halfAge);
    float crest = mix(1.0f, 0.05f, age < 0.5f ? travel : 1.0f - travel);
    float z = 0.4f * depth;
    float curve = 0.05f * (powr(lateral + 0.5f, 5.0f) - 1.0f);
    float4 front = z > crest ? stops[last] : rampColor(stops, last, z / crest + curve);
    float4 wake = rampColor(stops, last, z + curve);
    float span = 0.05f * (1.0f - exp2(10.0f * (age - 1.0f)));
    float blend = saturate((z - crest) / max(span, 1e-6f));
    front.a *= age + 1.0f;
    wake.a *= age;
    return mix(front, wake, blend);
}

fragment float4 powerUpFragment(
    LightPoint point [[stage_in]],
    constant int &edge [[buffer(0)]],
    constant int &count [[buffer(1)]],
    constant float4 *stops [[buffer(2)]],
    constant float &seconds [[buffer(3)]],
    constant float &rate [[buffer(4)]],
    constant float &delay [[buffer(5)]],
    constant float &release [[buffer(6)]],
    constant float &decay [[buffer(7)]],
    constant float &anchor [[buffer(8)]]) {
    float phase = 0.45f + 0.75f * seconds * rate - delay;
    float life = saturate(seconds * 10.0f) * saturate((release + decay - phase) / max(decay, 1e-6f));
    if (life <= 0.0f || uint(edge) > 3u || count < 1) return 0.0f;

    float2 axes = (edge & 1) ? point.uv.yx : point.uv;
    float bias = (0.5f - saturate(anchor)) * saturate(1.0f - 1.5f * seconds);
    float lateral = abs(axes.x - 0.5f + bias * (1.0f - abs(2.0f * axes.x - 1.0f)));
    float depth = saturate(((edge == 1 || edge == 2) ? 1.0f - axes.y : axes.y) * 1.25f - 0.25f);
    if (edge & 1) depth = 1.0f - depth;
    float spread = 0.5f + ((edge == 1 || edge == 2) ? -0.25f : 0.25f) * (depth - 0.5f);
    float width = smoothstep(0.0f, 0.45f, spread - lateral)
                * smoothstep(0.0f, 0.45f, spread + lateral);
    float ends = smoothstep(0.0f, 0.2f, depth) * smoothstep(0.0f, 0.15f, 1.0f - depth);
    float4 ink = sheetColor(stops, min(count, 8) - 1, lateral, depth, phase);
    return lightPixel(displayColor(ink.xyz), 0.05f * life * ends * width * ink.a);
}
