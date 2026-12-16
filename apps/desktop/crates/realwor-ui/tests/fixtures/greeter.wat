;; Minimal Realwor plugin used by the UI execution tests.
;; Logs "hello from greeter" (info) and returns {"ok":true}.
(module
  (import "realwor" "log" (func $log (param i32 i32 i32)))
  (memory (export "memory") 1)
  (global $bump (mut i32) (i32.const 1024))

  (func (export "realwor_alloc") (param $len i32) (result i32)
    (local $ptr i32)
    (local.set $ptr (global.get $bump))
    (global.set $bump
      (i32.and
        (i32.add (i32.add (local.get $ptr) (local.get $len)) (i32.const 7))
        (i32.const -8)))
    (local.get $ptr))

  (func (export "realwor_run") (param $in_ptr i32) (param $in_len i32) (result i64)
    (call $log (i32.const 2) (i32.const 4096) (i32.const 18))
    (i64.or (i64.shl (i64.const 11) (i64.const 32)) (i64.const 8192)))

  (data (i32.const 4096) "hello from greeter")
  (data (i32.const 8192) "{\"ok\":true}")
)
