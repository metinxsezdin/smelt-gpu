; Own vertex shader mirroring cap8 h_q16 / xb_hq: half4 attribute q to a no_perspective varying; position = pos.
source_filename = "vh_q16.ll"

define <{ <4 x half>, <4 x float> }> @vh_q16(<4 x float> %pos, <4 x half> %q) {
  %o1 = insertvalue <{ <4 x half>, <4 x float> }> undef, <4 x half> %q, 0
  %o2 = insertvalue <{ <4 x half>, <4 x float> }> %o1, <4 x float> %pos, 1
  ret <{ <4 x half>, <4 x float> }> %o2
}

!air.vertex = !{!0}
!0 = !{ptr @vh_q16, !1, !4}
!1 = !{!2, !3}
!2 = !{!"air.vertex_output", !"user(v0)", !"air.arg_type_name", !"half4", !"air.arg_name", !"v0"}
!3 = !{!"air.position", !"air.arg_type_name", !"float4", !"air.arg_name", !"position"}
!4 = !{!5, !6}
!5 = !{i32 0, !"air.vertex_input", !"air.location_index", i32 0, i32 1, !"air.arg_type_name", !"float4", !"air.arg_name", !"pos"}
!6 = !{i32 1, !"air.vertex_input", !"air.location_index", i32 1, i32 1, !"air.arg_type_name", !"half4", !"air.arg_name", !"q"}
