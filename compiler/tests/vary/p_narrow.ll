; Own fragment shader: i8 / i16 arithmetic that wraps (mul, add, ashr, signed compare, sext, trunc), from a varying.
source_filename = "p_narrow.ll"

define <4 x float> @p_narrow(<4 x float> %v) {
  %x = extractelement <4 x float> %v, i32 0
  %b = fptoui float %x to i8
  %m = mul i8 %b, 3
  %a = add i8 %m, -56
  %s = sext i8 %a to i32
  %f0 = sitofp i32 %s to float
  %sh = ashr i8 %a, 2
  %f1 = sitofp i8 %sh to float
  %lt = icmp slt i8 %a, 0
  %f2 = select i1 %lt, float 1.000000e+00, float 0.000000e+00
  %w = zext i8 %a to i16
  %w2 = mul i16 %w, 300
  %t = trunc i16 %w2 to i8
  %f3 = uitofp i8 %t to float
  %r0 = insertelement <4 x float> undef, float %f0, i32 0
  %r1 = insertelement <4 x float> %r0, float %f1, i32 1
  %r2 = insertelement <4 x float> %r1, float %f2, i32 2
  %r3 = insertelement <4 x float> %r2, float %f3, i32 3
  ret <4 x float> %r3
}

!air.fragment = !{!0}
!0 = !{ptr @p_narrow, !1, !3}
!1 = !{!2}
!2 = !{!"air.render_target", i32 0, i32 0, !"air.arg_type_name", !"float4"}
!3 = !{!4}
!4 = !{i32 0, !"air.fragment_input", !"generated(1vDv4_f)", !"air.center", !"air.no_perspective", !"air.arg_type_name", !"float4", !"air.arg_name", !"v"}
