// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
Texture2D<float4> picture : register(t0);
SamplerState linear_clamp : register(s0);

/* As `Constants` in screen.cpp. */
cbuffer Drawing : register(b0) {
    float4 across, down;    /* factors for x, y and 1 that lead from a place in the window to one in the picture, 0 to 1 */
    float4 tone[3];
    float exponent;         /* 0 leaves the colours alone */
    float split;            /* left of this column the original shows, the lower half of a paired texture */
    float halves;           /* 2 for a paired texture */
    float inset;            /* half a line, or the halves would run into one another */
};

/* One triangle that covers the target. */
float4 vs_main(uint id : SV_VertexID) : SV_Position {
    const float2 corner = float2((id << 1) & 2, id & 2);
    return float4(corner * float2(2, -2) + float2(-1, 1), 0, 1);
}

float4 ps_main(float4 at : SV_Position) : SV_Target {
    const float3 here = float3(at.xy, 1);
    float2 uv = float2(dot(across.xyz, here), dot(down.xyz, here));
    if (halves > 1) uv.y = (clamp(uv.y, inset, 1 - inset) + (at.x < split ? 1 : 0)) / 2;
    float3 c = picture.SampleLevel(linear_clamp, uv, 0).rgb;
    if (exponent > 0) {
        const float4 from = float4(c, 1);
        c = pow(saturate(float3(dot(tone[0], from), dot(tone[1], from), dot(tone[2], from))), exponent);
    }
    return float4(c, 1);
}
