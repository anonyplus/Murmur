// A fullscreen triangle covers only the small indicator swap chain.
float4 vs_main(uint id : SV_VertexID) : SV_Position {
    return float4(id == 1 ? 3 : -1, id == 2 ? -3 : 1, 0, 1);
}

Texture2D backdrop : register(t0);
SamplerState linearClamp : register(s0);
cbuffer Indicator : register(b0) {
    float4 body;    // centre, half size
    float4 motion;  // time, rms, opacity, transcribing
    float4 shape;   // notch weld, top, canvas height, orb
    float4 bars[4];
};

float4 ps_main(float4 pos : SV_Position) : SV_Target {
    float2 q = pos.xy - body.xy;
    float2 halfSize = max(body.zw, 0.5);
    float radius = min(halfSize.x, halfSize.y);
    float edge = shape.y ? pos.y : shape.z - pos.y;
    // Weld the notch to the bezel and keep the two free corners rounded.
    float weld = smoothstep(0, 1, shape.x);
    float2 delta = abs(q) - halfSize;
    delta.y = lerp(delta.y, edge - 2 * halfSize.y, weld);
    delta.x -= weld * 5 * pow(saturate(1 - edge / 8), 2);
    radius = lerp(radius, min(10, radius), weld);
    float2 d = delta + radius;
    float sdf = length(max(d, 0)) + min(max(d.x, d.y), 0) - radius;
    float2 normal = float2(ddx(sdf), ddy(sdf));
    clip(1 - sdf);

    // Bilinear taps on a two-pixel grid approximate a tent at half resolution.
    float rim = saturate(1 + sdf / 6);
    float2 texel = 1 / float2(body.x * 2, shape.z);
    float2 uv = (pos.xy - normal * (rim * rim * 6)) * texel;
    float2 dx = float2(texel.x * 2, 0);
    float2 dy = float2(0, texel.y * 2);
    float3 glass = backdrop.SampleLevel(linearClamp, uv, 0).rgb * 0.5;
    glass += 0.125 * (backdrop.SampleLevel(linearClamp, uv + dx, 0).rgb
                    + backdrop.SampleLevel(linearClamp, uv - dx, 0).rgb
                    + backdrop.SampleLevel(linearClamp, uv + dy, 0).rgb
                    + backdrop.SampleLevel(linearClamp, uv - dy, 0).rgb);
    float x = q.x / halfSize.x;
    float y = q.y / halfSize.y;
    float phase = motion.x * (motion.w ? 5 : 3) + x * 4;
    float3 spectrum = 0.55 + 0.45 * cos(phase + float3(0, 4.18879, 2.0944));
    float lane = saturate(x * 0.67 + 0.5) * 16;
    uint i = min(15u, (uint)lane);
    float level = saturate(bars[i / 4][i % 4] + motion.y * 0.45);
    float wave = sin(phase) * 0.23;
    float amplitude = motion.w ? 0.32 + wave : 0.10 + level * 0.64;
    float bar = saturate((amplitude - abs(y)) * halfSize.y + 0.5)
              * saturate((0.31 - abs(frac(lane) - 0.5)) * halfSize.x / 10)
              * step(abs(x), 0.74);
    float glow = saturate(1 - abs(y - wave) - x * x * 0.6);
    if (shape.w) {
        bar = saturate((0.26 + amplitude * 0.48 - length(float2(x,y))) * radius);
    }
    float fresnel = rim * rim * rim * (0.37 - normal.y * 0.21);
    float3 color = glass * 0.34 + 0.045 + fresnel
                 + spectrum * glow * (0.46 + 0.32 * motion.y);
    color = lerp(color, 0.65 + spectrum * 0.35, bar);
    float alpha = saturate(0.5 - sdf) * motion.z;
    return float4(saturate(color) * alpha, alpha);
}
