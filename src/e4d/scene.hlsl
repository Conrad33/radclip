// Draws a recording's scene: triangles with a colour at each corner, some with a texture.

cbuffer Eye : register(b0) {
    float4 turn;      // sine and cosine of the camera's yaw, then of its pitch
    float distance;   // from what it turns around
    float near;
    float2 scale;     // from units a unit away to the screen
};
cbuffer Place : register(b1) {
    float4 place;     // where the mesh is, from what the camera turns around
};
cbuffer Flow : register(b2) {
    float4 flow[256]; // how far each texture has moved
};
Texture2DArray textures : register(t0);
SamplerState s : register(s0);

struct I {
    float3 at : POSITION;
    float4 colour : COLOR;
    float2 uv : TEXCOORD0;
    uint tex : TEXCOORD1;
    float lift : TEXCOORD2;
};

struct V {
    float4 pos : SV_Position;
    noperspective float4 colour : COLOR;
    float2 uv : TEXCOORD0;
    nointerpolation uint tex : TEXCOORD1;
};

V scene_vs(I i) {
    float3 p = i.at + place.xyz;
    float right = p.x * turn.y + p.y * turn.x;
    float away = p.y * turn.y - p.x * turn.x;
    float far = distance + away * turn.w - p.z * turn.z;
    float up = away * turn.z + p.z * turn.w;
    V o;
    // depth is one over the distance, so nearer is greater
    o.pos = float4(right * scale.x, up * scale.y, near * far / max(far - i.lift, 1), far);
    o.colour = i.colour;
    o.uv = i.uv;
    o.tex = i.tex;
    if (i.tex > 0 && i.tex <= 256) o.uv += flow[i.tex - 1].xy;
    return o;
}

float4 shade(V i) {
    // textures are stored multiplied by their opacity, so their edges stay clean when made smaller
    float4 t = textures.Sample(s, float3(i.uv, i.tex > 0 ? i.tex - 1 : 0));
    if (i.tex == 0) return float4(pow(saturate(i.colour.rgb), 0.8), i.colour.a);
    clip(t.a - 0.5);
    return float4(pow(saturate(t.rgb / t.a), 0.8) * i.colour.rgb, i.colour.a);
}

float4 scene_ps(V i) : SV_Target { return shade(i); }

// Only depth, for what isn't see-through.
float4 scene_depth(V i) : SV_Target {
    float4 c = shade(i);
    clip(c.a - 0.999);
    return c;
}
