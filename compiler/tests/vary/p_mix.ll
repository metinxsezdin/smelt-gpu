; Own fragment shader: mix (fsub then fma) and llvm.fmuladd (fma) of computed values from a varying.
source_filename = "p_mix.ll"

define <4 x float> @p_mix(<4 x float> %v) {
  %x = extractelement <4 x float> %v, i32 0
  %y = extractelement <4 x float> %v, i32 1
  %z = extractelement <4 x float> %v, i32 2
  %m = call fast float @air.fast_mix.f32(float %x, float %y, float %z)
  %f = call float @llvm.fmuladd.f32(float %x, float %y, float %z)
  %xy = shufflevector <4 x float> %v, <4 x float> undef, <2 x i32> <i32 0, i32 1>
  %yx = shufflevector <4 x float> %v, <4 x float> undef, <2 x i32> <i32 1, i32 0>
  %zz = shufflevector <4 x float> %v, <4 x float> undef, <2 x i32> <i32 2, i32 2>
  %mv = call <2 x float> @air.mix.v2f32(<2 x float> %xy, <2 x float> %yx, <2 x float> %zz)
  %m0 = extractelement <2 x float> %mv, i32 0
  %m1 = extractelement <2 x float> %mv, i32 1
  %r0 = insertelement <4 x float> undef, float %m, i32 0
  %r1 = insertelement <4 x float> %r0, float %f, i32 1
  %r2 = insertelement <4 x float> %r1, float %m0, i32 2
  %r3 = insertelement <4 x float> %r2, float %m1, i32 3
  ret <4 x float> %r3
}

declare float @air.fast_mix.f32(float, float, float)
declare float @llvm.fmuladd.f32(float, float, float)
declare <2 x float> @air.mix.v2f32(<2 x float>, <2 x float>, <2 x float>)

!air.fragment = !{!0}
!0 = !{ptr @p_mix, !1, !3}
!1 = !{!2}
!2 = !{!"air.render_target", i32 0, i32 0, !"air.arg_type_name", !"float4"}
!3 = !{!4}
!4 = !{i32 0, !"air.fragment_input", !"generated(1vDv4_f)", !"air.center", !"air.no_perspective", !"air.arg_type_name", !"float4", !"air.arg_name", !"v"}
