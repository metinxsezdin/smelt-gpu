; Hand-written varying test shader v28 (captures b28).
source_filename = "v28.ll"

define <4 x float> @v28(<4 x float> %position, <4 x float> %v0, <4 x float> %v1) {
  %r = fadd <4 x float> %v0, %v1
  ret <4 x float> %r
}

!air.fragment = !{!0}
!0 = !{ptr @v28, !1, !3}
!1 = !{!2}
!2 = !{!"air.render_target", i32 0, i32 0, !"air.arg_type_name", !"float4", !"air.arg_name", !"color"}
!3 = !{!4, !5, !6}
!4 = !{i32 0, !"air.position", !"air.center", !"air.no_perspective", !"air.arg_type_name", !"float4", !"air.arg_name", !"position", !"air.arg_unused"}
!5 = !{i32 1, !"air.fragment_input", !"generated(2v0Dv4_f)", !"air.center", !"air.perspective", !"air.arg_type_name", !"float4", !"air.arg_name", !"v0"}
!6 = !{i32 2, !"air.fragment_input", !"generated(2v1Dv4_f)", !"air.center", !"air.perspective", !"air.arg_type_name", !"float4", !"air.arg_name", !"v1"}
