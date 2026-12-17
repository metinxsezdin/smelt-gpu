; Vertex shader of cap7 k14-k31 (vb=1 vcomp=4): v = (0.375, 0.625, 0.875, 1.0), position = pos.
source_filename = "vk20.ll"

define <{ <4 x float>, <4 x float> }> @vk20(<4 x float> %pos) {
  %o1 = insertvalue <{ <4 x float>, <4 x float> }> undef, <4 x float> <float 0.375, float 0.625, float 0.875, float 1.0>, 0
  %o2 = insertvalue <{ <4 x float>, <4 x float> }> %o1, <4 x float> %pos, 1
  ret <{ <4 x float>, <4 x float> }> %o2
}

!air.vertex = !{!0}
!0 = !{ptr @vk20, !1, !4}
!1 = !{!2, !3}
!2 = !{!"air.vertex_output", !"user(v0)", !"air.arg_type_name", !"float4", !"air.arg_name", !"v0"}
!3 = !{!"air.position", !"air.arg_type_name", !"float4", !"air.arg_name", !"position"}
!4 = !{!5}
!5 = !{i32 0, !"air.vertex_input", !"air.location_index", i32 0, i32 1, !"air.arg_type_name", !"float4", !"air.arg_name", !"pos"}
