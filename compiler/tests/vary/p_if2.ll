; Own fragment shader: an arm of several blocks with a nested branch on computed conditions, arms without side effects (if-conversion).
source_filename = "p_if2.ll"

define <4 x float> @p_if2(ptr addrspace(2) %u) {
entry:
  %c = load <4 x float>, ptr addrspace(2) %u, align 16
  %x = extractelement <4 x float> %c, i32 0
  %y = extractelement <4 x float> %c, i32 1
  %p = fcmp ogt float %x, 5.000000e-01
  br i1 %p, label %a1, label %b1
a1:
  %a = fmul float %x, 2.000000e+00
  br label %a2
a2:
  %q = fcmp olt float %y, 0.000000e+00
  br i1 %q, label %neg, label %ajoin
neg:
  %n = fsub float %a, %y
  br label %ajoin
ajoin:
  %s = phi float [ %n, %neg ], [ %a, %a2 ]
  br label %join
b1:
  %b = fmul float %x, 5.000000e-01
  br label %join
join:
  %r = phi float [ %s, %ajoin ], [ %b, %b1 ]
  %o0 = insertelement <4 x float> undef, float %r, i32 0
  %o1 = insertelement <4 x float> %o0, float %y, i32 1
  %o2 = insertelement <4 x float> %o1, float 0.000000e+00, i32 2
  %o3 = insertelement <4 x float> %o2, float 1.000000e+00, i32 3
  ret <4 x float> %o3
}

!air.fragment = !{!0}
!0 = !{ptr @p_if2, !1, !3}
!1 = !{!2}
!2 = !{!"air.render_target", i32 0, i32 0, !"air.arg_type_name", !"float4"}
!3 = !{!5}
!5 = !{i32 0, !"air.buffer", !"air.buffer_size", i32 16, !"air.location_index", i32 0, i32 1, !"air.read", !"air.address_space", i32 2, !"air.arg_type_name", !"float4", !"air.arg_name", !"u"}
