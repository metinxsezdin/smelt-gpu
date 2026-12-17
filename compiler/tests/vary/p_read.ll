; Own fragment shader (the cap10 i01_rep shape, written here): colour 0 = in-place read of colour 0 * 0.5 + uniform * 0.5.
source_filename = "p_read.ll"

define <4 x float> @p_read(<4 x float> %d, ptr addrspace(2) %u) {
  %c = load <4 x float>, ptr addrspace(2) %u, align 16
  %a = fmul <4 x float> %d, <float 5.000000e-01, float 5.000000e-01, float 5.000000e-01, float 5.000000e-01>
  %b = fmul <4 x float> %c, <float 5.000000e-01, float 5.000000e-01, float 5.000000e-01, float 5.000000e-01>
  %r = fadd <4 x float> %a, %b
  ret <4 x float> %r
}

!air.fragment = !{!0}
!0 = !{ptr @p_read, !1, !3}
!1 = !{!2}
!2 = !{!"air.render_target", i32 0, i32 0, !"air.arg_type_name", !"float4"}
!3 = !{!4, !5}
!4 = !{i32 0, !"air.render_target", i32 0, !"air.arg_type_name", !"float4", !"air.arg_name", !"d"}
!5 = !{i32 1, !"air.buffer", !"air.buffer_size", i32 16, !"air.location_index", i32 0, i32 1, !"air.read", !"air.address_space", i32 2, !"air.arg_type_name", !"float4", !"air.arg_name", !"u"}
