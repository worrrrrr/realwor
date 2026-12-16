;; Emits ten log records; the host log limits must cap retention.
(module
  (import "realwor" "log" (func $log (param i32 i32 i32)))
  (memory (export "memory") 1)

  (func (export "realwor_alloc") (param i32) (result i32)
    (i32.const 1024))

  (func (export "realwor_run") (param i32) (param i32) (result i64)
    (local $i i32)
    (loop $l
      (call $log (i32.const 2) (i32.const 4096) (i32.const 18))
      (local.set $i (i32.add (local.get $i) (i32.const 1)))
      (br_if $l (i32.lt_s (local.get $i) (i32.const 10))))
    (i64.or (i64.shl (i64.const 11) (i64.const 32)) (i64.const 8192)))

  (data (i32.const 4096) "hello from greeter")
  (data (i32.const 8192) "{\"ok\":true}")
)
