; Own fragment shader: a branch on a constant condition, a phi on the join and a dead block (as specialised function
; constants leave them); must lower to the plain move of the varying.
source_filename = "p_cfg_dyn.ll"

define <4 x float> @p_cfg_dyn(<4 x float> %position, <4 x float> %v) {
entry:
  %x = extractelement <4 x float> %v, i32 0
  %c = fcmp ogt float %x, 0.5
  br i1 %c, label %a, label %b
b:
  br label %j
a:
  br label %j
j:
  %r = phi <4 x float> [ %v, %a ], [ zeroinitializer, %b ]
  ret <4 x float> %r
}

!air.fragment = !{!0}
!0 = !{ptr @p_cfg_dyn, !1, !3}
!1 = !{!2}
!2 = !{!"air.render_target", i32 0, i32 0, !"air.arg_type_name", !"float4", !"air.arg_name", !"color"}
!3 = !{!4, !5}
!4 = !{i32 0, !"air.position", !"air.center", !"air.no_perspective", !"air.arg_type_name", !"float4", !"air.arg_name", !"position", !"air.arg_unused"}
!5 = !{i32 1, !"air.fragment_input", !"generated(2v0Dv4_f)", !"air.center", !"air.no_perspective", !"air.arg_type_name", !"float4", !"air.arg_name", !"v0"}
