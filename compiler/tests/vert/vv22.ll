; Hand-written vertex shader mirroring capture v22_vary: v = (33, 90, 150, 195) / 255 (stored first), position = (pos.xy, 0.5, 1.0).
source_filename = "vv22.ll"

define <{ <4 x float>, <4 x float> }> @vv22(<2 x float> %pos) {
  %x = extractelement <2 x float> %pos, i32 0
  %y = extractelement <2 x float> %pos, i32 1
  %a = insertelement <4 x float> <float undef, float undef, float 0.5, float 1.0>, float %x, i32 0
  %p = insertelement <4 x float> %a, float %y, i32 1
  %o1 = insertvalue <{ <4 x float>, <4 x float> }> undef, <4 x float> <float 0x3FC09090A0000000, float 0x3FD69696A0000000, float 0x3FE2D2D2E0000000, float 0x3FE8787880000000>, 0
  %o2 = insertvalue <{ <4 x float>, <4 x float> }> %o1, <4 x float> %p, 1
  ret <{ <4 x float>, <4 x float> }> %o2
}

!air.vertex = !{!0}
!0 = !{ptr @vv22, !1, !4}
!1 = !{!2, !3}
!2 = !{!"air.vertex_output", !"user(v0)", !"air.arg_type_name", !"float4", !"air.arg_name", !"v0"}
!3 = !{!"air.position", !"air.arg_type_name", !"float4", !"air.arg_name", !"position"}
!4 = !{!5}
!5 = !{i32 0, !"air.vertex_input", !"air.location_index", i32 0, i32 1, !"air.arg_type_name", !"float2", !"air.arg_name", !"pos"}
