; Hand-written varying test shader p_mul_k (captures b29 (refused)).
source_filename = "p_mul_k.ll"

define <4 x float> @p_mul_k(<4 x float> %position, <4 x float> %v0) {
  %r = fmul <4 x float> %v0, <float 0.5, float 0.5, float 0.5, float 0.5>
  ret <4 x float> %r
}

!air.fragment = !{!0}
!0 = !{ptr @p_mul_k, !1, !3}
!1 = !{!2}
!2 = !{!"air.render_target", i32 0, i32 0, !"air.arg_type_name", !"float4", !"air.arg_name", !"color"}
!3 = !{!4, !5}
!4 = !{i32 0, !"air.position", !"air.center", !"air.no_perspective", !"air.arg_type_name", !"float4", !"air.arg_name", !"position", !"air.arg_unused"}
!5 = !{i32 1, !"air.fragment_input", !"generated(2v0Dv4_f)", !"air.center", !"air.perspective", !"air.arg_type_name", !"float4", !"air.arg_name", !"v0"}
