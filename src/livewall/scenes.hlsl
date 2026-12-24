// The built-in scenes. Drawn at half the size of the screen: everything in them is soft, so nothing is lost by it.
cbuffer Now : register(b0) {
    float2 size;   // of the picture, in pixels
    float time;    // seconds
    float hour;    // of the day, 0 to 24
    float scene;   // 0 aurora, 1 sky, 2 waves
    float3 pad;
};

// One triangle over everything, clockwise: the other way round it would be seen from behind and left out.
float4 vs(uint i : SV_VertexID) : SV_Position {
    return float4(i == 2 ? 3.0 : -1.0, i == 1 ? 3.0 : -1.0, 0.0, 1.0);
}

float hash(float2 p) {
    p = frac(p * float2(123.34, 345.45));
    p += dot(p, p + 34.345);
    return frac(p.x * p.y);
}

float noise(float2 p) {
    float2 i = floor(p), f = frac(p);
    f = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    return lerp(lerp(hash(i), hash(i + float2(1, 0)), f.x), lerp(hash(i + float2(0, 1)), hash(i + 1.0), f.x), f.y);
}

// Stars, each twinkling at its own pace. `p` in heights of the screen.
float stars(float2 p) {
    float2 g = p * 24.0, i = floor(g), f = frac(g) - 0.5;
    float s = hash(i);
    float2 o = (float2(hash(i + 3.1), hash(i + 7.7)) - 0.5) * 0.7;
    float r = 0.05 + 0.07 * hash(i + 1.9);
    return smoothstep(r, 0.0, length(f - o)) * step(0.88, s) * (0.6 + 0.4 * sin(time * (0.4 + s) + s * 40.0));
}

float3 aurora(float2 uv, float2 p) {
    float t = time * 0.03;
    float3 c = lerp(float3(0.012, 0.022, 0.065), float3(0.035, 0.085, 0.15), uv.y * uv.y);
    c += stars(p) * (1.0 - uv.y) * 0.8;
    [unroll] for (int i = 0; i < 3; i++) {
        float k = i * 7.3;
        // The lower edge of the curtain winds along; above it the light fades.
        float edge = 0.44 + 0.13 * i + (noise(float2(p.x * (1.1 + 0.35 * i) + t * (1.0 + 0.3 * i), k + t * 0.6)) - 0.5) * 0.42;
        float up = edge - uv.y;
        float fold = noise(float2(p.x * 2.3 - t * 1.4, k + 3.0)) * 5.0;
        float rays = 0.45 + 0.55 * noise(float2(p.x * 9.0 + fold, k + t * 5.0));
        float light = smoothstep(-0.035, 0.03, up) * exp(-max(up, 0.0) * (4.6 - 0.9 * rays)) * rays;
        float here = smoothstep(0.18, 0.72, noise(float2(p.x * 0.8 - t * 0.8, k + 11.0 + t * 0.5)));
        c += lerp(float3(0.10, 0.78, 0.52), float3(0.42, 0.20, 0.78), saturate(up * 2.6)) * light * (0.25 + 0.75 * here) * (0.85 - 0.18 * i);
    }
    return c;
}

// Colors of the sky at the top and at the horizon for the hour.
void sky_colors(float h, out float3 top, out float3 low) {
    const float at[7] = { 0.0, 5.0, 7.0, 12.0, 17.0, 19.5, 24.0 };
    const float3 tops[7] = { float3(0.015, 0.03, 0.09), float3(0.05, 0.08, 0.22), float3(0.25, 0.42, 0.68), float3(0.16, 0.42, 0.78), float3(0.24, 0.38, 0.66), float3(0.09, 0.09, 0.26), float3(0.015, 0.03, 0.09) };
    const float3 lows[7] = { float3(0.05, 0.09, 0.19), float3(0.35, 0.24, 0.36), float3(0.98, 0.74, 0.56), float3(0.66, 0.84, 0.97), float3(0.99, 0.76, 0.52), float3(0.62, 0.28, 0.36), float3(0.05, 0.09, 0.19) };
    top = tops[0]; low = lows[0];
    [unroll] for (int i = 0; i < 6; i++) {
        float f = smoothstep(at[i], at[i + 1], h);
        top = lerp(top, tops[i + 1], f);
        low = lerp(low, lows[i + 1], f);
    }
}

float3 sky(float2 uv, float2 p) {
    float3 top, low;
    sky_colors(hour, top, low);
    float3 c = lerp(top, low, pow(saturate(uv.y), 1.5));
    float night = 1.0 - smoothstep(4.5, 6.5, hour) + smoothstep(19.0, 21.0, hour);
    c += stars(p) * saturate(night) * saturate(1.0 - uv.y * 1.3);
    // Thin clouds that drift.
    float2 d = p * float2(0.8, 2.2) + float2(time * 0.006, 0.0);
    float cloud = noise(d) * 0.55 + noise(d * 2.1 + 3.7) * 0.3 + noise(d * 4.3 + 9.2) * 0.15;
    c = lerp(c, lerp(c, float3(1, 1, 1), 0.55), smoothstep(0.52, 0.85, cloud) * (1.0 - 0.8 * saturate(night)) * smoothstep(0.05, 0.35, uv.y));
    return c;
}

float3 waves(float2 uv, float2 p) {
    float3 c = lerp(float3(0.07, 0.15, 0.29), float3(0.22, 0.42, 0.55), smoothstep(0.0, 0.5, uv.y));
    [unroll] for (int i = 0; i < 7; i++) {
        float k = i / 6.0;
        // Nearer waves are lower on the screen, larger, and darker.
        float y = 0.36 + k * 0.52 + sin(p.x * (2.6 - k * 1.2) + time * (0.10 + 0.05 * k) + i * 1.9) * (0.018 + 0.034 * k) + sin(p.x * (5.1 - k * 2.0) - time * 0.09 + i * 2.7) * (0.007 + 0.012 * k);
        float below = uv.y - y;
        float3 w = lerp(float3(0.17, 0.47, 0.60), float3(0.03, 0.09, 0.20), pow(k, 0.8));
        w += float3(0.10, 0.17, 0.19) * exp(-max(below, 0.0) * 26.0) * (1.0 - 0.55 * k); // light on the crest
        c = lerp(c, w, smoothstep(-0.0015, 0.0025, below));
    }
    return c;
}

float4 ps(float4 at : SV_Position) : SV_Target {
    float2 uv = at.xy / size;
    float2 p = float2(uv.x * size.x / size.y, uv.y);
    float3 c = scene < 0.5 ? aurora(uv, p) : scene < 1.5 ? sky(uv, p) : waves(uv, p);
    // A grain of less than one step hides the bands soft colors would show.
    return float4(saturate(c + (hash(at.xy + frac(time)) - 0.5) / 170.0), 1.0);
}
