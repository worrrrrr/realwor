;; Attempts to read ../secret.txt (outside the workspace). The host must
;; reject it; the guest logs "escape-leak" if it ever receives bytes.
(module
  (import "realwor" "log" (func $log (param i32 i32 i32)))
  (import "realwor" "read_file" (func $read (param i32 i32 i32 i32) (result i32)))
  (memory (export "memory") 1)

  (func (export "realwor_alloc") (param i32) (result i32)
    (i32.const 1024))

  (func (export "realwor_run") (param $in_ptr i32) (param $in_len i32) (result i64)
    (local $n i32)
    (local.set $n
      (call $read (i32.const 4352) (i32.const 13) (i32.const 8192) (i32.const 4096)))
    (if (i32.ge_s (local.get $n) (i32.const 0))
      (then (call $log (i32.const 2) (i32.const 4480) (i32.const 11)))
      (else (call $log (i32.const 1) (i32.const 4416) (i32.const 13))))
    (i64.or (i64.shl (i64.const 11) (i64.const 32)) (i64.const 4544)))

  (data (i32.const 4352) "../secret.txt")
  (data (i32.const 4416) "escape-denied")
  (data (i32.const 4480) "escape-leak")
  (data (i32.const 4544) "{\"ok\":true}")
)
