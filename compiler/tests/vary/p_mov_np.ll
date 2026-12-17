; Hand-written varying test shader p_mov_np (captures k16, k17, k20, k22).
source_filename = "p_mov_np.ll"

define <4 x float> @p_mov_np(<4 x float> %position, <4 x float> %v0) {
  ret <4 x float> %v0
}

!air.fragment = !{!0}
!0 = !{ptr @p_mov_np, !1, !3}
!1 = !{!2}
!2 = !{!"air.render_target", i32 0, i32 0, !"air.arg_type_name", !"float4", !"air.arg_name", !"color"}
!3 = !{!4, !5}
!4 = !{i32 0, !"air.position", !"air.center", !"air.no_perspective", !"air.arg_type_name", !"float4", !"air.arg_name", !"position", !"air.arg_unused"}
!5 = !{i32 1, !"air.fragment_input", !"generated(2v0Dv4_f)", !"air.center", !"air.no_perspective", !"air.arg_type_name", !"float4", !"air.arg_name", !"v0"}
