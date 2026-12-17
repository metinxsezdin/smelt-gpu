; Own fragment for the 5ad492e8d7 shape: the noperspective half4 colour varying to colour target 0.
source_filename = "p_hm.ll"

define <4 x float> @p_hm(<4 x float> %position, <4 x half> %col) {
  %c = fpext <4 x half> %col to <4 x float>
  ret <4 x float> %c
}

!air.fragment = !{!0}
!0 = !{ptr @p_hm, !1, !3}
!1 = !{!2}
!2 = !{!"air.render_target", i32 0, i32 0, !"air.arg_type_name", !"float4", !"air.arg_name", !"color"}
!3 = !{!4, !5}
!4 = !{i32 0, !"air.position", !"air.center", !"air.no_perspective", !"air.arg_type_name", !"float4", !"air.arg_name", !"position", !"air.arg_unused"}
!5 = !{i32 1, !"air.fragment_input", !"user(col)", !"air.center", !"air.no_perspective", !"air.arg_type_name", !"half4", !"air.arg_name", !"col"}
