; Hand-written vertex shader mirroring capture v00_vb: position = (pos.xy, 0.5, 1.0).
source_filename = "vv00.ll"

define <4 x float> @vv00(<2 x float> %pos) {
  %x = extractelement <2 x float> %pos, i32 0
  %y = extractelement <2 x float> %pos, i32 1
  %a = insertelement <4 x float> <float undef, float undef, float 0.5, float 1.0>, float %x, i32 0
  %b = insertelement <4 x float> %a, float %y, i32 1
  ret <4 x float> %b
}

!air.vertex = !{!0}
!0 = !{ptr @vv00, !1, !3}
!1 = !{!2}
!2 = !{!"air.position", !"air.arg_type_name", !"float4", !"air.arg_name", !"position"}
!3 = !{!4}
!4 = !{i32 0, !"air.vertex_input", !"air.location_index", i32 0, i32 1, !"air.arg_type_name", !"float2", !"air.arg_name", !"pos"}
