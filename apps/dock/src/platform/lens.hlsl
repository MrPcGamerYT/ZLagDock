// Clear, thick glass with a rounded edge, one quad a bubble.
Texture2D behind : register(t0);
SamplerState near : register(s0);
cbuffer Scene : register(b0) {
    float4 copy;    // size of the picture; where its corner is
    float4 target;  // size
    float4 look;    // vividness, bend, rim light
    float4 panes[64]; // two each: x y w h | radius, how much of it shows
};
struct V { float4 at : SV_Position; float2 p : P; nointerpolation float4 box : B; nointerpolation float2 more : M; };

static const float SHADOW = 0.3;  // how far it reaches, of the thickness

V vs(uint i : SV_VertexID, uint n : SV_InstanceID) {
    V o; o.box = panes[n * 2]; o.more = panes[n * 2 + 1].xy;
    float pad = ceil(SHADOW * 1.3 * min(o.box.z, o.box.w));
    float2 k = float2(i & 1, i >> 1);
    o.p = lerp(o.box.xy - pad, o.box.xy + o.box.zw + pad, k);
    o.at = float4(o.p / target.xy * float2(2, -2) + float2(-1, 1), 0, 1);
    return o;
}

// How far outside a box with corners `r` a point is, from its middle.
float far(float2 p, float2 half_, float r) {
    float2 q = abs(p) - half_ + r;
    return length(max(q, 0)) + min(max(q.x, q.y), 0) - r;
}

float4 ps(V i) : SV_Target {
    float2 half_ = i.box.zw / 2, p = i.p - i.box.xy - half_;
    float least = min(i.box.z, i.box.w), r = min(i.more.x, least / 2);
    float d = -far(p, half_, r); // in from the edge
    float a = saturate(d + 0.5);

    // The shadow, outside only.
    float s = saturate(1 - max(far(p - float2(0, 0.06 * least), half_, r), 0) / (SHADOW * least));
    float4 shadow = float4(0, 0, 0, 0.11 * s * s * (1 - a));
    if (a <= 0) return shadow * i.more.y;

    // The way out: rounder than the box, so a square corner doesn't fold the picture.
    float round = min(max(r * 1.5, 0.36 * least), least / 2);
    float2 q = abs(p) - half_ + round;
    float2 n = sign(p) * (min(q.x, q.y) > 0 ? normalize(q) : q.x > q.y ? float2(1, 0) : float2(0, 1));

    // A quarter of a circle at the edge: the rim looks far in, mirrored; the middle, straight through.
    float band = min(0.36 * least, 20), bend = min(0.65 * least, 60) * look.y;
    float2 to = i.p - copy.zw;
    float4 c = 0;
    if (d >= band) {
        c = behind.SampleLevel(near, to / copy.xy, 0);
    } else {
        [unroll] for (int k = 0; k < 4; k++) {
            float t = saturate(1 - max(d + (k - 1.5) * 0.25, 0) / band);
            float2 off = n * bend * (1 - sqrt(1 - t * t));
            c.r += behind.SampleLevel(near, (to - off * 1.09) / copy.xy, 0).r;
            c.ga += behind.SampleLevel(near, (to - off) / copy.xy, 0).ga;
            c.b += behind.SampleLevel(near, (to - off * 0.91) / copy.xy, 0).b;
        }
        c /= 4;
    }
    c.rgb = saturate(lerp(dot(c.rgb, float3(0.299, 0.587, 0.114)), c.rgb, look.x));
    // Light from above, some coming out below: a glint, never an outline.
    float lit = n.y < 0 ? n.y * n.y : 0.6 * n.y * n.y;
    c.rgb += look.z * (0.12 + lit) * (exp(-max(d, 0) / 0.8) * 0.7 + exp(-max(d, 0) / 2.5) * 0.25);
    return (float4(saturate(c.rgb) * a, c.a * a) + shadow) * i.more.y;
}
