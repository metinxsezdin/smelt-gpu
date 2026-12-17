; Own fragment shader (the blur shape of pipeline 020335d65f, written here): 4 explicit-LOD samples of one texture at
; uv + D[i] * step (step and lod from buffer 0), weighted sum to colour 0.
source_filename = "p_blur4.ll"

define <4 x float> @p_blur4(<2 x float> %uv, ptr addrspace(1) %t, ptr addrspace(2) %s, ptr addrspace(2) %f) {
  %sl = load <4 x float>, ptr addrspace(2) %f, align 16
  %st = shufflevector <4 x float> %sl, <4 x float> undef, <2 x i32> <i32 0, i32 1>
  %lod = extractelement <4 x float> %sl, i32 2
  %d0 = fmul <2 x float> %st, <float -1.500000e+00, float -5.000000e-01>
  %c0 = fadd <2 x float> %uv, %d0
  %x0 = call <4 x float> @air.sample_texture_2d.v4f32(ptr addrspace(1) %t, ptr addrspace(2) %s, <2 x float> %c0, i1 true, <2 x i32> zeroinitializer, i1 true, float %lod, i32 0)
  %w0 = fmul <4 x float> %x0, <float 1.250000e-01, float 1.250000e-01, float 1.250000e-01, float 1.250000e-01>
  %a0 = fadd <4 x float> zeroinitializer, %w0
  %d1 = fmul <2 x float> %st, <float 5.000000e-01, float -1.500000e+00>
  %c1 = fadd <2 x float> %uv, %d1
  %x1 = call <4 x float> @air.sample_texture_2d.v4f32(ptr addrspace(1) %t, ptr addrspace(2) %s, <2 x float> %c1, i1 true, <2 x i32> zeroinitializer, i1 true, float %lod, i32 0)
  %w1 = fmul <4 x float> %x1, <float 2.500000e-01, float 2.500000e-01, float 2.500000e-01, float 2.500000e-01>
  %a1 = fadd <4 x float> %a0, %w1
  %d2 = fmul <2 x float> %st, <float 1.500000e+00, float 5.000000e-01>
  %c2 = fadd <2 x float> %uv, %d2
  %x2 = call <4 x float> @air.sample_texture_2d.v4f32(ptr addrspace(1) %t, ptr addrspace(2) %s, <2 x float> %c2, i1 true, <2 x i32> zeroinitializer, i1 true, float %lod, i32 0)
  %w2 = fmul <4 x float> %x2, <float 3.750000e-01, float 3.750000e-01, float 3.750000e-01, float 3.750000e-01>
  %a2 = fadd <4 x float> %a1, %w2
  %d3 = fmul <2 x float> %st, <float -5.000000e-01, float 1.500000e+00>
  %c3 = fadd <2 x float> %uv, %d3
  %x3 = call <4 x float> @air.sample_texture_2d.v4f32(ptr addrspace(1) %t, ptr addrspace(2) %s, <2 x float> %c3, i1 true, <2 x i32> zeroinitializer, i1 true, float %lod, i32 0)
  %w3 = fmul <4 x float> %x3, <float 2.500000e-01, float 2.500000e-01, float 2.500000e-01, float 2.500000e-01>
  %a3 = fadd <4 x float> %a2, %w3
  ret <4 x float> %a3
}

declare <4 x float> @air.sample_texture_2d.v4f32(ptr addrspace(1), ptr addrspace(2), <2 x float>, i1, <2 x i32>, i1, float, i32)

!air.fragment = !{!0}
!0 = !{ptr @p_blur4, !1, !3}
!1 = !{!2}
!2 = !{!"air.render_target", i32 0, i32 0, !"air.arg_type_name", !"float4"}
!3 = !{!4, !5, !6, !7}
!4 = !{i32 0, !"air.fragment_input", !"generated(2uvDv2_f)", !"air.center", !"air.perspective", !"air.arg_type_name", !"float2", !"air.arg_name", !"uv"}
!5 = !{i32 1, !"air.texture", !"air.location_index", i32 0, i32 1, !"air.sample", !"air.arg_type_name", !"texture2d<float, sample>", !"air.arg_name", !"t"}
!6 = !{i32 2, !"air.sampler", !"air.location_index", i32 0, i32 1, !"air.arg_type_name", !"sampler", !"air.arg_name", !"s"}
!7 = !{i32 3, !"air.buffer", !"air.buffer_size", i32 16, !"air.location_index", i32 0, i32 1, !"air.read", !"air.address_space", i32 2, !"air.arg_type_name", !"float4", !"air.arg_name", !"f"}
