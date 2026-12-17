; Hand-written vertex shader mirroring capture o16_v3b2: v0 = (off.xy, pos.z, 1.0) (stored first), position = (pos.xy, 0.5, 1.0).
source_filename = "vo16.ll"

define <{ <4 x float>, <4 x float> }> @vo16(<3 x float> %pos, <2 x float> %off) {
  %x = extractelement <3 x float> %pos, i32 0
  %y = extractelement <3 x float> %pos, i32 1
  %z = extractelement <3 x float> %pos, i32 2
  %ox = extractelement <2 x float> %off, i32 0
  %oy = extractelement <2 x float> %off, i32 1
  %v1 = insertelement <4 x float> <float undef, float undef, float undef, float 1.0>, float %ox, i32 0
  %v2 = insertelement <4 x float> %v1, float %oy, i32 1
  %v = insertelement <4 x float> %v2, float %z, i32 2
  %a = insertelement <4 x float> <float undef, float undef, float 0.5, float 1.0>, float %x, i32 0
  %p = insertelement <4 x float> %a, float %y, i32 1
  %o1 = insertvalue <{ <4 x float>, <4 x float> }> undef, <4 x float> %v, 0
  %o2 = insertvalue <{ <4 x float>, <4 x float> }> %o1, <4 x float> %p, 1
  ret <{ <4 x float>, <4 x float> }> %o2
}

!air.vertex = !{!0}
!0 = !{ptr @vo16, !1, !4}
!1 = !{!2, !3}
!2 = !{!"air.vertex_output", !"user(v0)", !"air.arg_type_name", !"float4", !"air.arg_name", !"v0"}
!3 = !{!"air.position", !"air.arg_type_name", !"float4", !"air.arg_name", !"position"}
!4 = !{!5, !6}
!5 = !{i32 0, !"air.vertex_input", !"air.location_index", i32 0, i32 1, !"air.arg_type_name", !"float3", !"air.arg_name", !"pos"}
!6 = !{i32 1, !"air.vertex_input", !"air.location_index", i32 1, i32 1, !"air.arg_type_name", !"float2", !"air.arg_name", !"off"}
