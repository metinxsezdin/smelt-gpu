; Own fragment shader: path walk test, K = 7 (switch, nested branch, nested phis, phis with values from skipped edges).
source_filename = "p_cfg_k7.ll"

define <4 x float> @p_cfg_k7(<4 x float> %position, <4 x float> %v0) {
entry:
  %x = extractelement <4 x float> %v0, i32 0
  switch i32 7, label %d [ i32 0, label %a
                             i32 1, label %b
                             i32 2, label %c ]
a:
  %r1 = fmul float %x, 2.0
  br label %j
b:
  %r2 = fadd float %x, 1.0
  br label %j
c:
  %r3 = fsub float %x, 3.0
  br label %inner
inner:
  %cnd = icmp sgt i32 7, 1
  br i1 %cnd, label %c2, label %j
c2:
  %r4 = fmul float %r3, %r3
  br label %j
d:
  %r5 = fmul float %x, %x
  br label %j
j:
  %r = phi float [ %r1, %a ], [ %r2, %b ], [ %r3, %inner ], [ %r4, %c2 ], [ %r5, %d ]
  %cond2 = icmp eq i32 7, 0
  br i1 %cond2, label %e, label %j2
e:
  %s = fadd float %r, 10.0
  br label %j2
j2:
  %t = phi float [ %r, %j ], [ %s, %e ]
  %o0 = insertelement <4 x float> undef, float %t, i32 0
  %o1 = insertelement <4 x float> %o0, float %t, i32 1
  %o2 = insertelement <4 x float> %o1, float %r, i32 2
  %o3 = insertelement <4 x float> %o2, float %x, i32 3
  ret <4 x float> %o3
}

!air.fragment = !{!0}
!0 = !{ptr @p_cfg_k7, !1, !3}
!1 = !{!2}
!2 = !{!"air.render_target", i32 0, i32 0, !"air.arg_type_name", !"float4", !"air.arg_name", !"color"}
!3 = !{!4, !5}
!4 = !{i32 0, !"air.position", !"air.center", !"air.no_perspective", !"air.arg_type_name", !"float4", !"air.arg_name", !"position", !"air.arg_unused"}
!5 = !{i32 1, !"air.fragment_input", !"generated(2v0Dv4_f)", !"air.center", !"air.no_perspective", !"air.arg_type_name", !"float4", !"air.arg_name", !"v0"}
