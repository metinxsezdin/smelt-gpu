; Own fragment shader: saturate / clamp of computed values (max then min), and half fabs, from a varying.
source_filename = "p_clamp.ll"

define <4 x float> @p_clamp(<4 x float> %v) {
  %x = extractelement <4 x float> %v, i32 0
  %y = extractelement <4 x float> %v, i32 1
  %s = call fast float @air.fast_saturate.f32(float %x)
  %c = call fast float @air.fast_clamp.f32(float %y, float -5.000000e-01, float 2.500000e-01)
  %xh = fptrunc float %x to half
  %ah = call half @air.fabs.f16(half %xh)
  %a = fpext half %ah to float
  %t = fmul float %x, 2.000000e+00
  %st = call float @air.saturate.f32(float %t)
  %r0 = insertelement <4 x float> undef, float %s, i32 0
  %r1 = insertelement <4 x float> %r0, float %c, i32 1
  %r2 = insertelement <4 x float> %r1, float %a, i32 2
  %r3 = insertelement <4 x float> %r2, float %st, i32 3
  ret <4 x float> %r3
}

declare float @air.fast_saturate.f32(float)
declare float @air.fast_clamp.f32(float, float, float)
declare half @air.fabs.f16(half)
declare float @air.saturate.f32(float)

!air.fragment = !{!0}
!0 = !{ptr @p_clamp, !1, !3}
!1 = !{!2}
!2 = !{!"air.render_target", i32 0, i32 0, !"air.arg_type_name", !"float4"}
!3 = !{!4}
!4 = !{i32 0, !"air.fragment_input", !"generated(1vDv4_f)", !"air.center", !"air.no_perspective", !"air.arg_type_name", !"float4", !"air.arg_name", !"v"}
