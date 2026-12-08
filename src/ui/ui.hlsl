// The interface: egui's triangles, in points, with premultiplied colours in sRGB.

cbuffer Screen : register(b0) {
    float2 size;
    float2 pad;
};

struct In {
    float2 pos : POSITION;
    float2 uv : TEXCOORD;
    float4 col : COLOR;
};

struct Out {
    float4 pos : SV_POSITION;
    float2 uv : TEXCOORD;
    float4 col : COLOR;
};

Out ui_vs(In i) {
    Out o;
    o.pos = float4(i.pos.x / size.x * 2.0 - 1.0, 1.0 - i.pos.y / size.y * 2.0, 0.0, 1.0);
    o.uv = i.uv;
    o.col = i.col;
    return o;
}

Texture2D tex : register(t0);
SamplerState smp : register(s0);

float4 ui_ps(Out i) : SV_TARGET {
    return i.col * tex.Sample(smp, i.uv);
}
