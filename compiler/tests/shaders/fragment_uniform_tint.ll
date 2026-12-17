; Written for smelt-shaderc: colour = varying * u.tint, with constant expressions the folder must
; fold (2.0 * 0.25), must not fold (1.0 / 3.0: fdiv) and must not fold (2^-149 * 1.0: subnormal).
source_filename = "fragment_uniform_tint.ll"

define <4 x float> @fragment_uniform_tint(<4 x float> %position, <4 x float> %color, ptr addrspace(2) %tint) {
  %t = load <4 x float>, ptr addrspace(2) %tint, align 16
  %c = fmul <4 x float> %color, %t
  %half = fmul float 2.0, 2.500000e-01
  %third = fdiv float 1.0, 3.0
  %tiny = fmul float 0x36A0000000000000, 1.0
  %x = extractelement <4 x float> %c, i32 0
  %x1 = fmul float %x, %half
  %y = extractelement <4 x float> %c, i32 1
  %y1 = fadd float %y, %third
  %w = extractelement <4 x float> %c, i32 3
  %w1 = fadd float %w, %tiny
  %r0 = insertelement <4 x float> %c, float %x1, i32 0
  %r1 = insertelement <4 x float> %r0, float %y1, i32 1
  %r2 = insertelement <4 x float> %r1, float %w1, i32 3
  ret <4 x float> %r2
}

!air.fragment = !{!0}
!0 = !{ptr @fragment_uniform_tint, !1, !3}
!1 = !{!2}
!2 = !{!"air.render_target", i32 0, i32 0, !"air.arg_type_name", !"float4", !"air.arg_name", !"color"}
!3 = !{!4, !5, !6}
!4 = !{i32 0, !"air.position", !"air.center", !"air.no_perspective", !"air.arg_type_name", !"float4", !"air.arg_name", !"position", !"air.arg_unused"}
!5 = !{i32 1, !"air.fragment_input", !"user(color)", !"air.center", !"air.perspective", !"air.arg_type_name", !"float4", !"air.arg_name", !"color"}
!6 = !{i32 2, !"air.buffer", !"air.buffer_size", i32 16, !"air.location_index", i32 0, i32 1, !"air.read", !"air.address_space", i32 2, !"air.arg_type_name", !"float4", !"air.arg_name", !"tint"}
