; Written for smelt-shaderc: the four integer operations the USC notes decode (shl, and, mul, sub),
; plus compare/select and conversions, on two words of an input buffer; results at out[8*tid + k].
source_filename = "kernel_int_ops.ll"

define void @kernel_int_ops(ptr addrspace(1) %in, ptr addrspace(1) %out, i32 %tid) {
  %a = load i32, ptr addrspace(1) %in, align 4
  %bp = getelementptr inbounds i32, ptr addrspace(1) %in, i64 1
  %b = load i32, ptr addrspace(1) %bp, align 4
  %sh = and i32 %b, 31
  %r0 = shl i32 %a, %sh
  %r1 = and i32 %a, %b
  %r2 = mul i32 %a, %b
  %r3 = sub i32 %a, %b
  %lt = icmp ult i32 %a, %b
  %r4 = select i1 %lt, i32 %a, i32 %b
  %f = uitofp i32 %a to float
  %g = fmul float %f, 5.000000e-01
  %r5 = fptoui float %g to i32
  %k = mul i32 6, 7
  %r6 = add i32 %r3, %k
  %r7 = ashr i32 %r3, 3
  %base = shl i32 %tid, 3
  %i0 = zext i32 %base to i64
  %p0 = getelementptr inbounds i32, ptr addrspace(1) %out, i64 %i0
  store i32 %r0, ptr addrspace(1) %p0, align 4
  %p1 = getelementptr inbounds i32, ptr addrspace(1) %p0, i64 1
  store i32 %r1, ptr addrspace(1) %p1, align 4
  %p2 = getelementptr inbounds i32, ptr addrspace(1) %p0, i64 2
  store i32 %r2, ptr addrspace(1) %p2, align 4
  %p3 = getelementptr inbounds i32, ptr addrspace(1) %p0, i64 3
  store i32 %r3, ptr addrspace(1) %p3, align 4
  %p4 = getelementptr inbounds i32, ptr addrspace(1) %p0, i64 4
  store i32 %r4, ptr addrspace(1) %p4, align 4
  %p5 = getelementptr inbounds i32, ptr addrspace(1) %p0, i64 5
  store i32 %r5, ptr addrspace(1) %p5, align 4
  %p6 = getelementptr inbounds i32, ptr addrspace(1) %p0, i64 6
  store i32 %r6, ptr addrspace(1) %p6, align 4
  %p7 = getelementptr inbounds i32, ptr addrspace(1) %p0, i64 7
  store i32 %r7, ptr addrspace(1) %p7, align 4
  ret void
}

!air.kernel = !{!0}
!0 = !{ptr @kernel_int_ops, !1, !2}
!1 = !{}
!2 = !{!3, !4, !5}
!3 = !{i32 0, !"air.buffer", !"air.buffer_size", i32 8, !"air.location_index", i32 0, i32 1, !"air.read", !"air.address_space", i32 1, !"air.arg_type_name", !"uint", !"air.arg_name", !"in"}
!4 = !{i32 1, !"air.buffer", !"air.location_index", i32 1, i32 1, !"air.read_write", !"air.address_space", i32 1, !"air.arg_type_name", !"uint", !"air.arg_name", !"out"}
!5 = !{i32 2, !"air.thread_position_in_grid", !"air.arg_type_name", !"uint", !"air.arg_name", !"tid"}
