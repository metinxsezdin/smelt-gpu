; Own fragment shader: intrinsics on constants that lowering folds or lowers exactly (any of a constant i8 compare,
; sqrt / fwidth of constants, half fmax), the shape of INTR-NOTES' function-constant uses.
source_filename = "p_fold.ll"

define <4 x float> @p_fold(<4 x float> %v) {
  %c = icmp ne <4 x i8> <i8 0, i8 0, i8 3, i8 0>, zeroinitializer
  %a = call i1 @air.any.v4i1(<4 x i1> %c)
  %s = call float @air.fast_sqrt.f32(float 2.250000e+00)
  %w = call float @air.fwidth.f32(float 5.000000e-01)
  %h = call half @air.fmax.f16(half 0xH3C00, half 0xH4000)
  %hf = fpext half %h to float
  %x = extractelement <4 x float> %v, i32 0
  %sel = select i1 %a, float %x, float 0.000000e+00
  %r0 = insertelement <4 x float> undef, float %sel, i32 0
  %r1 = insertelement <4 x float> %r0, float %s, i32 1
  %r2 = insertelement <4 x float> %r1, float %w, i32 2
  %r3 = insertelement <4 x float> %r2, float %hf, i32 3
  ret <4 x float> %r3
}

declare i1 @air.any.v4i1(<4 x i1>)
declare float @air.fast_sqrt.f32(float)
declare float @air.fwidth.f32(float)
declare half @air.fmax.f16(half, half)

!air.fragment = !{!0}
!0 = !{ptr @p_fold, !1, !3}
!1 = !{!2}
!2 = !{!"air.render_target", i32 0, i32 0, !"air.arg_type_name", !"float4"}
!3 = !{!4}
!4 = !{i32 0, !"air.fragment_input", !"generated(1vDv4_f)", !"air.center", !"air.no_perspective", !"air.arg_type_name", !"float4", !"air.arg_name", !"v"}
