; Hand-written vertex shader with arithmetic (position = pos * 2): refused until vertex ALU is decoded.
source_filename = "vv_alu.ll"

define <4 x float> @vv_alu(<4 x float> %pos) {
  %p = fmul <4 x float> %pos, <float 2.0, float 2.0, float 2.0, float 2.0>
  ret <4 x float> %p
}

!air.vertex = !{!0}
!0 = !{ptr @vv_alu, !1, !3}
!1 = !{!2}
!2 = !{!"air.position", !"air.arg_type_name", !"float4", !"air.arg_name", !"position"}
!3 = !{!4}
!4 = !{i32 0, !"air.vertex_input", !"air.location_index", i32 0, i32 1, !"air.arg_type_name", !"float4", !"air.arg_name", !"pos"}
