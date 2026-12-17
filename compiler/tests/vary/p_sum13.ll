; Own fragment shader (same shape as pipeline 020335d65f, written here): 13 explicit-LOD samples of one texture at
; uv + step * D[i] (step and lod from buffer 0), centre and 3 groups of 4 summed, each times one literal, to colour 0.
source_filename = "p_sum13.ll"

define <4 x float> @p_sum13(<2 x float> %uv, ptr addrspace(1) %t, ptr addrspace(2) %s, ptr addrspace(2) %f) {
  %sl = load <4 x float>, ptr addrspace(2) %f, align 16
  %st = shufflevector <4 x float> %sl, <4 x float> undef, <2 x i32> <i32 0, i32 1>
  %lod = extractelement <4 x float> %sl, i32 2
  %d0 = fmul <2 x float> %st, <float -2.000000e+00, float -1.000000e+00>
  %c0 = fadd <2 x float> %uv, %d0
  %x0 = call <4 x float> @air.sample_texture_2d.v4f32(ptr addrspace(1) %t, ptr addrspace(2) %s, <2 x float> %c0, i1 true, <2 x i32> zeroinitializer, i1 true, float %lod, i32 0)
  %d1 = fmul <2 x float> %st, <float 1.000000e+00, float -2.000000e+00>
  %c1 = fadd <2 x float> %uv, %d1
  %x1 = call <4 x float> @air.sample_texture_2d.v4f32(ptr addrspace(1) %t, ptr addrspace(2) %s, <2 x float> %c1, i1 true, <2 x i32> zeroinitializer, i1 true, float %lod, i32 0)
  %d2 = fmul <2 x float> %st, <float 2.000000e+00, float 1.000000e+00>
  %c2 = fadd <2 x float> %uv, %d2
  %x2 = call <4 x float> @air.sample_texture_2d.v4f32(ptr addrspace(1) %t, ptr addrspace(2) %s, <2 x float> %c2, i1 true, <2 x i32> zeroinitializer, i1 true, float %lod, i32 0)
  %d3 = fmul <2 x float> %st, <float -1.000000e+00, float 2.000000e+00>
  %c3 = fadd <2 x float> %uv, %d3
  %x3 = call <4 x float> @air.sample_texture_2d.v4f32(ptr addrspace(1) %t, ptr addrspace(2) %s, <2 x float> %c3, i1 true, <2 x i32> zeroinitializer, i1 true, float %lod, i32 0)
  %d4 = fmul <2 x float> %st, <float -3.000000e+00, float 0.000000e+00>
  %c4 = fadd <2 x float> %uv, %d4
  %x4 = call <4 x float> @air.sample_texture_2d.v4f32(ptr addrspace(1) %t, ptr addrspace(2) %s, <2 x float> %c4, i1 true, <2 x i32> zeroinitializer, i1 true, float %lod, i32 0)
  %d5 = fmul <2 x float> %st, <float 0.000000e+00, float -3.000000e+00>
  %c5 = fadd <2 x float> %uv, %d5
  %x5 = call <4 x float> @air.sample_texture_2d.v4f32(ptr addrspace(1) %t, ptr addrspace(2) %s, <2 x float> %c5, i1 true, <2 x i32> zeroinitializer, i1 true, float %lod, i32 0)
  %c6 = fadd <2 x float> %uv, zeroinitializer
  %x6 = call <4 x float> @air.sample_texture_2d.v4f32(ptr addrspace(1) %t, ptr addrspace(2) %s, <2 x float> %c6, i1 true, <2 x i32> zeroinitializer, i1 true, float %lod, i32 0)
  %d7 = fmul <2 x float> %st, <float 3.000000e+00, float 0.000000e+00>
  %c7 = fadd <2 x float> %uv, %d7
  %x7 = call <4 x float> @air.sample_texture_2d.v4f32(ptr addrspace(1) %t, ptr addrspace(2) %s, <2 x float> %c7, i1 true, <2 x i32> zeroinitializer, i1 true, float %lod, i32 0)
  %d8 = fmul <2 x float> %st, <float 0.000000e+00, float 3.000000e+00>
  %c8 = fadd <2 x float> %uv, %d8
  %x8 = call <4 x float> @air.sample_texture_2d.v4f32(ptr addrspace(1) %t, ptr addrspace(2) %s, <2 x float> %c8, i1 true, <2 x i32> zeroinitializer, i1 true, float %lod, i32 0)
  %d9 = fmul <2 x float> %st, <float -1.000000e+00, float -1.000000e+00>
  %c9 = fadd <2 x float> %uv, %d9
  %x9 = call <4 x float> @air.sample_texture_2d.v4f32(ptr addrspace(1) %t, ptr addrspace(2) %s, <2 x float> %c9, i1 true, <2 x i32> zeroinitializer, i1 true, float %lod, i32 0)
  %d10 = fmul <2 x float> %st, <float 1.000000e+00, float 1.000000e+00>
  %c10 = fadd <2 x float> %uv, %d10
  %x10 = call <4 x float> @air.sample_texture_2d.v4f32(ptr addrspace(1) %t, ptr addrspace(2) %s, <2 x float> %c10, i1 true, <2 x i32> zeroinitializer, i1 true, float %lod, i32 0)
  %d11 = fmul <2 x float> %st, <float 1.000000e+00, float -1.000000e+00>
  %c11 = fadd <2 x float> %uv, %d11
  %x11 = call <4 x float> @air.sample_texture_2d.v4f32(ptr addrspace(1) %t, ptr addrspace(2) %s, <2 x float> %c11, i1 true, <2 x i32> zeroinitializer, i1 true, float %lod, i32 0)
  %d12 = fmul <2 x float> %st, <float -1.000000e+00, float 1.000000e+00>
  %c12 = fadd <2 x float> %uv, %d12
  %x12 = call <4 x float> @air.sample_texture_2d.v4f32(ptr addrspace(1) %t, ptr addrspace(2) %s, <2 x float> %c12, i1 true, <2 x i32> zeroinitializer, i1 true, float %lod, i32 0)
  %A1 = fadd <4 x float> %x5, %x2
  %A2 = fadd <4 x float> %A1, %x7
  %A3 = fadd <4 x float> %A2, %x10
  %Aw = fmul <4 x float> %A3, <float 1.250000e-01, float 1.250000e-01, float 1.250000e-01, float 1.250000e-01>
  %B1 = fadd <4 x float> %x3, %x1
  %B2 = fadd <4 x float> %B1, %x9
  %B3 = fadd <4 x float> %B2, %x11
  %Bw = fmul <4 x float> %B3, <float 6.250000e-02, float 6.250000e-02, float 6.250000e-02, float 6.250000e-02>
  %C1 = fadd <4 x float> %x4, %x0
  %C2 = fadd <4 x float> %C1, %x8
  %C3 = fadd <4 x float> %C2, %x12
  %Cw = fmul <4 x float> %C3, <float 3.125000e-02, float 3.125000e-02, float 3.125000e-02, float 3.125000e-02>
  %cw = fmul <4 x float> %x6, <float 1.250000e-01, float 1.250000e-01, float 1.250000e-01, float 1.250000e-01>
  %r1 = fadd <4 x float> %Aw, %cw
  %r2 = fadd <4 x float> %r1, %Bw
  %r3 = fadd <4 x float> %r2, %Cw
  ret <4 x float> %r3
}

declare <4 x float> @air.sample_texture_2d.v4f32(ptr addrspace(1), ptr addrspace(2), <2 x float>, i1, <2 x i32>, i1, float, i32)

!air.fragment = !{!0}
!0 = !{ptr @p_sum13, !1, !3}
!1 = !{!2}
!2 = !{!"air.render_target", i32 0, i32 0, !"air.arg_type_name", !"float4"}
!3 = !{!4, !5, !6, !7}
!4 = !{i32 0, !"air.fragment_input", !"generated(2uvDv2_f)", !"air.center", !"air.perspective", !"air.arg_type_name", !"float2", !"air.arg_name", !"uv"}
!5 = !{i32 1, !"air.texture", !"air.location_index", i32 0, i32 1, !"air.sample", !"air.arg_type_name", !"texture2d<float, sample>", !"air.arg_name", !"t"}
!6 = !{i32 2, !"air.sampler", !"air.location_index", i32 0, i32 1, !"air.arg_type_name", !"sampler", !"air.arg_name", !"s"}
!7 = !{i32 3, !"air.buffer", !"air.buffer_size", i32 16, !"air.location_index", i32 0, i32 1, !"air.read", !"air.address_space", i32 2, !"air.arg_type_name", !"float4", !"air.arg_name", !"f"}
