; Hand-written varying test shader p_mul_sm_v (captures b27).
source_filename = "p_mul_sm_v.ll"

define <4 x float> @p_mul_sm_v(<4 x float> %position, <4 x float> %v0, ptr addrspace(2) %u) {
  %c = load <4 x float>, ptr addrspace(2) %u, align 16
  %r = fmul <4 x float> %v0, %c
  ret <4 x float> %r
}

!air.fragment = !{!0}
!0 = !{ptr @p_mul_sm_v, !1, !3}
!1 = !{!2}
!2 = !{!"air.render_target", i32 0, i32 0, !"air.arg_type_name", !"float4", !"air.arg_name", !"color"}
!3 = !{!4, !5, !6}
!4 = !{i32 0, !"air.position", !"air.center", !"air.no_perspective", !"air.arg_type_name", !"float4", !"air.arg_name", !"position", !"air.arg_unused"}
!5 = !{i32 1, !"air.fragment_input", !"generated(2v0Dv4_f)", !"air.center", !"air.perspective", !"air.arg_type_name", !"float4", !"air.arg_name", !"v0"}
!6 = !{i32 2, !"air.buffer", !"air.buffer_size", i32 16, !"air.location_index", i32 0, i32 1, !"air.read", !"air.address_space", i32 2, !"air.arg_type_name", !"float4", !"air.arg_name", !"c"}
