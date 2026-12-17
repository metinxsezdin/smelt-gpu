; Own fragment shader: private memory (alloca, GEP, stores of a vector and of lanes, loads of a lane, a vector and a
; whole struct) and nested insertvalue/extractvalue. out = (v.y, s.a[1], n.1.0 + v.x, s.a[0] * 2).
source_filename = "p_local.ll"

%S = type { <4 x float>, [2 x float] }
%N = type { <4 x float>, { float, float } }

define <4 x float> @p_local(<4 x float> %position, <4 x float> %v0) {
  %p = alloca %S, align 16
  %f0 = getelementptr inbounds %S, ptr %p, i64 0, i32 0
  store <4 x float> %v0, ptr %f0, align 16
  %x = extractelement <4 x float> %v0, i32 0
  %z = extractelement <4 x float> %v0, i32 2
  %a0 = getelementptr inbounds %S, ptr %p, i64 0, i32 1, i64 0
  store float %z, ptr %a0, align 4
  %a1 = getelementptr inbounds %S, ptr %p, i64 0, i32 1, i64 1
  %z2 = fadd float %z, 1.0
  store float %z2, ptr %a1, align 4
  %ly = getelementptr inbounds %S, ptr %p, i64 0, i32 0, i64 1
  %y = load float, ptr %ly, align 4
  %s = load %S, ptr %p, align 16
  %arr = extractvalue %S %s, 1
  %e1 = extractvalue [2 x float] %arr, 1
  %e0 = extractvalue %S %s, 1, 0
  %n0 = insertvalue %N undef, <4 x float> %v0, 0
  %n1 = insertvalue %N %n0, float %x, 1, 0
  %n2 = insertvalue %N %n1, float 3.0, 1, 1
  %q = extractvalue %N %n2, 1, 0
  %q2 = fadd float %q, %x
  %d = fmul float %e0, 2.0
  %o0 = insertelement <4 x float> undef, float %y, i32 0
  %o1 = insertelement <4 x float> %o0, float %e1, i32 1
  %o2 = insertelement <4 x float> %o1, float %q2, i32 2
  %o3 = insertelement <4 x float> %o2, float %d, i32 3
  ret <4 x float> %o3
}

!air.fragment = !{!0}
!0 = !{ptr @p_local, !1, !3}
!1 = !{!2}
!2 = !{!"air.render_target", i32 0, i32 0, !"air.arg_type_name", !"float4", !"air.arg_name", !"color"}
!3 = !{!4, !5}
!4 = !{i32 0, !"air.position", !"air.center", !"air.no_perspective", !"air.arg_type_name", !"float4", !"air.arg_name", !"position", !"air.arg_unused"}
!5 = !{i32 1, !"air.fragment_input", !"generated(2v0Dv4_f)", !"air.center", !"air.no_perspective", !"air.arg_type_name", !"float4", !"air.arg_name", !"v0"}
