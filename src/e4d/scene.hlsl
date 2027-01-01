// Draws a recording's scene: triangles with a colour at each corner, some with a texture.

cbuffer Eye : register(b0) {
    float4 turn;      // sine and cosine of the camera's yaw, then of its pitch
    float distance;   // from what it turns around
    float near;
    float2 scale;     // from units a unit away to the screen
    float2 shift;     // where the middle of what it sees is on the screen
    float brightness; // the power the game's colours are raised to
    float unused;
};
cbuffer Place : register(b1) {
    float4 place;     // where the mesh is, from what the camera turns around
    float4 turned;    // sine and cosine of its own yaw, how much of what lifts its triangles counts, and how
                      // much higher what's passing counts as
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
    float3 p = float3(i.at.x * turned.y + i.at.y * turned.x, i.at.y * turned.y - i.at.x * turned.x, i.at.z) + place.xyz;
    float right = p.x * turn.y + p.y * turn.x;
    float away = p.y * turn.y - p.x * turn.x;
    float far = distance + away * turn.w - p.z * turn.z;
    float up = away * turn.z + p.z * turn.w;
    float nearer = i.lift * turned.z;
    // where what the camera sees there would be, were it that much higher
    float over = distance * turn.z - p.z;
    if (i.tex >> 31 && over > 0) nearer += turned.w * min(far / over, 4);
    uint tex = i.tex & 0x7fffffff;
    V o;
    // depth is one over the distance, so nearer is greater
    o.pos = float4(right * scale.x + shift.x * far, up * scale.y + shift.y * far, near * far / max(far - nearer, 1), far);
    o.colour = i.colour;
    o.uv = i.uv;
    o.tex = tex;
    if (tex > 0 && tex <= 256) o.uv += flow[tex - 1].xy;
    return o;
}

float4 plain(float4 c) { return float4(pow(saturate(c.rgb), brightness), c.a); }

float4 shade(V i) {
    // textures are stored multiplied by their opacity, so their edges stay clean when made smaller
    float4 t = textures.Sample(s, float3(i.uv, i.tex > 0 ? i.tex - 1 : 0));
    if (i.tex == 0) return plain(i.colour);
    clip(t.a - 0.5);
    return float4(pow(saturate(t.rgb / t.a), brightness) * i.colour.rgb, i.colour.a);
}

float4 scene_ps(V i) : SV_Target { return shade(i); }

// The same for what has no textures. It leaves no pixels out, so the card can skip those behind something
// else before it works out their colour.
float4 scene_plain(V i) : SV_Target { return plain(i.colour); }

// Only depth, for what isn't see-through.
float4 scene_depth(V i) : SV_Target {
    float4 c = shade(i);
    clip(c.a - 0.999);
    return c;
}

// The flat pictures over it, from one texture with all of them. Places are in pixels, and in that texture's
// dots; `place` has what turns those into the screen's and the texture's own.
Texture2D dots : register(t1);
SamplerState smooth : register(s1);

struct F {
    float4 pos : SV_Position;
    float4 colour : COLOR;
    float2 uv : TEXCOORD0;
};

F flat_vs(float2 at : POSITION, float2 uv : TEXCOORD0, float4 colour : COLOR) {
    F o;
    o.pos = float4(at.x * place.x - 1, 1 - at.y * place.y, 1, 1);
    o.uv = uv;
    o.colour = colour;
    return o;
}

// Dots made larger stay sharp, with only the pixels between two of them mixed.
float4 dot_at(float2 uv, float2 width) {
    float2 middle = floor(uv + 0.5);
    float2 at = middle + clamp((uv - middle) / max(width, 0.0001), -0.5, 0.5);
    return dots.Sample(smooth, (width < 1 ? at : uv) * place.z);
}

float4 flat_ps(F i) : SV_Target {
    float2 x = ddx(i.uv), y = ddy(i.uv), width = abs(x) + abs(y);
    // four in each pixel, for when they're made smaller
    float4 c = dot_at(i.uv + (x + y) / 4, width) + dot_at(i.uv + (x - y) / 4, width)
        + dot_at(i.uv - (x + y) / 4, width) + dot_at(i.uv - (x - y) / 4, width);
    return c / 4 * float4(i.colour.rgb * i.colour.a, i.colour.a);
}
