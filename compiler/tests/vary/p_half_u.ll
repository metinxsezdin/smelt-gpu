; Hand-written varying test shader p_half_u (captures - (refused)).
; The #4 fragment shape: half4 varying times a half uniform.
source_filename = "p_half_u.ll"

define <4 x float> @p_half_u(<4 x float> %position, <4 x half> %v0, ptr addrspace(2) %u) {
  %c = load <4 x half>, ptr addrspace(2) %u, align 8
  %k = extractelement <4 x half> %c, i32 0
  %s0 = insertelement <4 x half> undef, half %k, i32 0
  %s = shufflevector <4 x half> %s0, <4 x half> undef, <4 x i32> zeroinitializer
  %r = fmul <4 x half> %v0, %s
  %o = fpext <4 x half> %r to <4 x float>
  ret <4 x float> %o
}

!air.fragment = !{!0}
!0 = !{ptr @p_half_u, !1, !3}
!1 = !{!2}
!2 = !{!"air.render_target", i32 0, i32 0, !"air.arg_type_name", !"float4", !"air.arg_name", !"color"}
!3 = !{!4, !5, !6}
!4 = !{i32 0, !"air.position", !"air.center", !"air.no_perspective", !"air.arg_type_name", !"float4", !"air.arg_name", !"position", !"air.arg_unused"}
!5 = !{i32 1, !"air.fragment_input", !"generated(2v0Dv4_f)", !"air.center", !"air.no_perspective", !"air.arg_type_name", !"half4", !"air.arg_name", !"v0"}
!6 = !{i32 2, !"air.buffer", !"air.buffer_size", i32 16, !"air.location_index", i32 0, i32 1, !"air.read", !"air.address_space", i32 2, !"air.arg_type_name", !"half4", !"air.arg_name", !"c"}
