; Own fragment shader: dot3 of v.xyz and v.zxy with w, dot2 and dot4 (capintr2 s_dotord order check).
source_filename = "p_dot.ll"

define <4 x float> @p_dot(<4 x float> %v) {
  %a = shufflevector <4 x float> %v, <4 x float> undef, <3 x i32> <i32 0, i32 1, i32 2>
  %b = shufflevector <4 x float> %v, <4 x float> undef, <3 x i32> <i32 2, i32 0, i32 1>
  %one = shufflevector <4 x float> %v, <4 x float> undef, <3 x i32> <i32 3, i32 3, i32 3>
  %r = call float @air.dot.v3f32(<3 x float> %a, <3 x float> %one)
  %g = call float @air.dot.v3f32(<3 x float> %b, <3 x float> %one)
  %xy = shufflevector <4 x float> %v, <4 x float> undef, <2 x i32> <i32 0, i32 1>
  %d2 = call float @air.dot.v2f32(<2 x float> %xy, <2 x float> %xy)
  %d4 = call float @air.dot.v4f32(<4 x float> %v, <4 x float> %v)
  %r0 = insertelement <4 x float> undef, float %r, i32 0
  %r1 = insertelement <4 x float> %r0, float %g, i32 1
  %r2 = insertelement <4 x float> %r1, float %d2, i32 2
  %r3 = insertelement <4 x float> %r2, float %d4, i32 3
  ret <4 x float> %r3
}

declare float @air.dot.v2f32(<2 x float>, <2 x float>)
declare float @air.dot.v3f32(<3 x float>, <3 x float>)
declare float @air.dot.v4f32(<4 x float>, <4 x float>)

!air.fragment = !{!0}
!0 = !{ptr @p_dot, !1, !3}
!1 = !{!2}
!2 = !{!"air.render_target", i32 0, i32 0, !"air.arg_type_name", !"float4"}
!3 = !{!4}
!4 = !{i32 0, !"air.fragment_input", !"generated(1vDv4_f)", !"air.center", !"air.no_perspective", !"air.arg_type_name", !"float4", !"air.arg_name", !"v"}
