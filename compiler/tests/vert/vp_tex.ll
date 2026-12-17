; Own vertex shader for phone_present with a vertex buffer: float4 position and float2 texture coordinate passed through
; (6 outputs: position, then uv), no uniform buffer.
source_filename = "vp_tex.ll"

define <{ <4 x float>, <2 x float> }> @vp_tex(<4 x float> %pos, <2 x float> %uv) {
  %r0 = insertvalue <{ <4 x float>, <2 x float> }> undef, <4 x float> %pos, 0
  %r1 = insertvalue <{ <4 x float>, <2 x float> }> %r0, <2 x float> %uv, 1
  ret <{ <4 x float>, <2 x float> }> %r1
}

!air.vertex = !{!0}
!0 = !{ptr @vp_tex, !1, !20}
!1 = !{!2, !3}
!2 = !{!"air.position", !"air.arg_type_name", !"float4", !"air.arg_name", !"position"}
!3 = !{!"air.vertex_output", !"user(uv)", !"air.arg_type_name", !"float2", !"air.arg_name", !"uv"}
!20 = !{!21, !22}
!21 = !{i32 0, !"air.vertex_input", !"air.location_index", i32 0, i32 1, !"air.arg_type_name", !"float4", !"air.arg_name", !"pos"}
!22 = !{i32 1, !"air.vertex_input", !"air.location_index", i32 1, i32 1, !"air.arg_type_name", !"float2", !"air.arg_name", !"uv"}
