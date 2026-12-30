// Draws a video frame: YUV planes to RGB, with HDR brought down to SDR. Also the small blurred copy of
// the picture that the controls' glass background uses.

cbuffer C : register(b0) {
    float4 r0, r1, r2;   // YUV to RGB, offset in w
    float4 crop;         // scale xy, offset zw: the picture inside the texture
    float4 rot;          // 2x2 matrix for rotated recordings
    float2 chroma;       // chroma sample offset
    float bits;          // scale for samples stored in fewer bits than the texture has
    int planes;          // 1: already RGB, 2: interleaved UV, 3: separate
    int transfer;        // 0: SDR, 1: PQ, 2: HLG
    int wide;            // 1: BT.2020 colours
    float peak;          // brightest level, in multiples of SDR white
    int pad;
    float4 target;       // one pixel xy, blur direction zw
};
Texture2D t0 : register(t0);
Texture2D t1 : register(t1);
Texture2D t2 : register(t2);
SamplerState s : register(s0);

struct V { float4 pos : SV_Position; float2 uv : TEXCOORD0; };

V vs(uint id : SV_VertexID) {
    V o;
    o.uv = float2((id << 1) & 2, id & 2);
    o.pos = float4(o.uv * float2(2, -2) + float2(-1, 1), 0, 1);
    return o;
}

float3 pq(float3 x) {
    float3 p = pow(saturate(x), 1.0 / 78.84375);
    return pow(max(p - 0.8359375, 0) / (18.8515625 - 18.6875 * p), 1.0 / 0.1593017578125) * (10000.0 / 203.0);
}

float hlg1(float x) {
    return x <= 0.5 ? x * x / 3.0 : (exp((x - 0.55991073) / 0.17883277) + 0.28466892) / 12.0;
}

float3 hlg(float3 x) {
    float3 l = float3(hlg1(saturate(x.r)), hlg1(saturate(x.g)), hlg1(saturate(x.b)));
    float y = dot(l, float3(0.2627, 0.678, 0.0593));
    return l * pow(max(y, 1e-5), 0.2) * (1000.0 / 203.0);
}

float srgb1(float x) {
    return x <= 0.0031308 ? x * 12.92 : 1.055 * pow(abs(x), 1.0 / 2.4) - 0.055;
}

float3 colour(float2 uv) {
    float2 p = uv - 0.5;
    p = float2(dot(rot.xy, p), dot(rot.zw, p)) + 0.5;
    p = p * crop.xy + crop.zw;
    if (planes == 1) return t0.SampleLevel(s, p, 0).rgb;
    float4 c = float4(t0.SampleLevel(s, p, 0).r, 0, 0, 1);
    float2 q = p + chroma;
    if (planes == 2) c.yz = t1.SampleLevel(s, q, 0).rg;
    else c.yz = float2(t1.SampleLevel(s, q, 0).r, t2.SampleLevel(s, q, 0).r);
    c.xyz *= bits;
    float3 rgb = float3(dot(r0, c), dot(r1, c), dot(r2, c));
    if (transfer == 0 && wide == 0) return saturate(rgb);
    float3 l;
    if (transfer == 1) l = pq(rgb);
    else if (transfer == 2) l = hlg(rgb);
    else l = pow(saturate(rgb), 2.4);
    if (transfer != 0) {
        // extended Reinhard on the brightest channel: SDR levels stay close, highlights roll off to white
        float m = max(max(l.r, l.g), max(l.b, 1e-5));
        l *= (1.0 + m / (peak * peak)) / (1.0 + m) * 1.35;
    }
    if (wide != 0) l = float3(dot(l, float3(1.6605, -0.5876, -0.0728)), dot(l, float3(-0.1246, 1.1329, -0.0083)), dot(l, float3(-0.0182, -0.1006, 1.1187)));
    l = saturate(l);
    return float3(srgb1(l.r), srgb1(l.g), srgb1(l.b));
}

float4 ps(V i) : SV_Target { return float4(colour(i.uv), 1); }

// 16 samples a pixel, for the small copy
float4 ps_small(V i) : SV_Target {
    float3 c = 0;
    for (int y = 0; y < 4; y++)
        for (int x = 0; x < 4; x++)
            c += colour(saturate(i.uv + (float2(x, y) - 1.5) / 4.0 * target.xy));
    return float4(c / 16.0, 1);
}

float4 ps_blur(V i) : SV_Target {
    float3 c = t0.SampleLevel(s, i.uv, 0).rgb * 0.1974;
    c += (t0.SampleLevel(s, i.uv + target.zw, 0).rgb + t0.SampleLevel(s, i.uv - target.zw, 0).rgb) * 0.1747;
    c += (t0.SampleLevel(s, i.uv + target.zw * 2, 0).rgb + t0.SampleLevel(s, i.uv - target.zw * 2, 0).rgb) * 0.1210;
    c += (t0.SampleLevel(s, i.uv + target.zw * 3, 0).rgb + t0.SampleLevel(s, i.uv - target.zw * 3, 0).rgb) * 0.0656;
    c += (t0.SampleLevel(s, i.uv + target.zw * 4, 0).rgb + t0.SampleLevel(s, i.uv - target.zw * 4, 0).rgb) * 0.0400;
    return float4(c, 1);
}
