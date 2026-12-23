; Own fragment shader: a load inside a branch, at a computed offset.
source_filename = "p_ifload_dyn.ll"

define <4 x float> @p_ifload_dyn(ptr addrspace(2) %u) {
entry:
  %x = load float, ptr addrspace(2) %u, align 4
  %p = fcmp ogt float %x, 5.000000e-01
  br i1 %p, label %arm, label %done
arm:
  %i = fptoui float %x to i32
  %j = zext i32 %i to i64
  %q = getelementptr inbounds float, ptr addrspace(2) %u, i64 %j
  %b = load float, ptr addrspace(2) %q, align 4
  br label %done
done:
  %r = phi float [ %b, %arm ], [ %x, %entry ]
  %o0 = insertelement <4 x float> undef, float %r, i32 0
  %o1 = insertelement <4 x float> %o0, float %x, i32 1
  %o2 = insertelement <4 x float> %o1, float 0.000000e+00, i32 2
  %o3 = insertelement <4 x float> %o2, float 1.000000e+00, i32 3
  ret <4 x float> %o3
}

!air.fragment = !{!0}
!0 = !{ptr @p_ifload_dyn, !1, !3}
!1 = !{!2}
!2 = !{!"air.render_target", i32 0, i32 0, !"air.arg_type_name", !"float4"}
!3 = !{!5}
!5 = !{i32 0, !"air.buffer", !"air.buffer_size", i32 16, !"air.location_index", i32 0, i32 1, !"air.read", !"air.address_space", i32 2, !"air.arg_type_name", !"float4", !"air.arg_name", !"u"}
