; Own kernel: the bounds check of a buffer read. The read must stay behind its branch.
source_filename = "k_ifload.ll"

define void @k_ifload(ptr addrspace(1) %in, ptr addrspace(1) %out, i32 %tid) {
entry:
  %n = load i32, ptr addrspace(1) %in, align 4
  %p = icmp ult i32 1, %n
  br i1 %p, label %arm, label %done
arm:
  %q = getelementptr inbounds i32, ptr addrspace(1) %in, i64 1
  %b = load i32, ptr addrspace(1) %q, align 4
  br label %done
done:
  %r = phi i32 [ %b, %arm ], [ 0, %entry ]
  store i32 %r, ptr addrspace(1) %out, align 4
  ret void
}

!air.kernel = !{!0}
!0 = !{ptr @k_ifload, !1, !2}
!1 = !{}
!2 = !{!3, !4, !5}
!3 = !{i32 0, !"air.buffer", !"air.location_index", i32 0, i32 1, !"air.read", !"air.address_space", i32 1, !"air.arg_type_name", !"uint", !"air.arg_name", !"in"}
!4 = !{i32 1, !"air.buffer", !"air.location_index", i32 1, i32 1, !"air.read_write", !"air.address_space", i32 1, !"air.arg_type_name", !"uint", !"air.arg_name", !"out"}
!5 = !{i32 2, !"air.thread_position_in_grid", !"air.arg_type_name", !"uint", !"air.arg_name", !"tid"}
