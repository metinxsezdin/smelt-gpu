; Written for smelt-shaderc: position = pos * u.scale + u.offset; colour varying = 1 - u.tint.
source_filename = "vertex_uniform_transform.ll"

%Uniforms = type { <4 x float>, <4 x float>, <4 x float> }

define <{ <4 x float>, <4 x float> }> @vertex_uniform_transform(<4 x float> %pos, ptr addrspace(2) %u) {
  %scale = load <4 x float>, ptr addrspace(2) %u, align 16
  %op = getelementptr inbounds %Uniforms, ptr addrspace(2) %u, i64 0, i32 1
  %offset = load <4 x float>, ptr addrspace(2) %op, align 16
  %tp = getelementptr inbounds %Uniforms, ptr addrspace(2) %u, i64 0, i32 2
  %tint = load <4 x float>, ptr addrspace(2) %tp, align 16
  %m = fmul <4 x float> %pos, %scale
  %p = fadd <4 x float> %m, %offset
  %c = fsub <4 x float> <float 1.0, float 1.0, float 1.0, float 1.0>, %tint
  %o1 = insertvalue <{ <4 x float>, <4 x float> }> undef, <4 x float> %p, 0
  %o2 = insertvalue <{ <4 x float>, <4 x float> }> %o1, <4 x float> %c, 1
  ret <{ <4 x float>, <4 x float> }> %o2
}

!air.vertex = !{!0}
!0 = !{ptr @vertex_uniform_transform, !1, !4}
!1 = !{!2, !3}
!2 = !{!"air.position", !"air.arg_type_name", !"float4", !"air.arg_name", !"position"}
!3 = !{!"air.vertex_output", !"user(color)", !"air.arg_type_name", !"float4", !"air.arg_name", !"color"}
!4 = !{!5, !6}
!5 = !{i32 0, !"air.vertex_input", !"air.location_index", i32 0, i32 1, !"air.arg_type_name", !"float4", !"air.arg_name", !"pos"}
!6 = !{i32 1, !"air.buffer", !"air.buffer_size", i32 48, !"air.location_index", i32 1, i32 1, !"air.read", !"air.address_space", i32 2, !"air.arg_type_name", !"Uniforms", !"air.arg_name", !"u"}
