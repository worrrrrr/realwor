;; Reads data.txt through the host workspace API and logs its contents
;; (or "read failed" when the host returns a negative code).
(module
  (import "realwor" "log" (func $log (param i32 i32 i32)))
  (import "realwor" "read_file" (func $read (param i32 i32 i32 i32) (result i32)))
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
    (local $n i32)
    (local.set $n
      (call $read (i32.const 4160) (i32.const 8) (i32.const 8192) (i32.const 4096)))
    (if (i32.ge_s (local.get $n) (i32.const 0))
      (then (call $log (i32.const 2) (i32.const 8192) (local.get $n)))
      (else (call $log (i32.const 1) (i32.const 4224) (i32.const 11))))
    (i64.or (i64.shl (i64.const 11) (i64.const 32)) (i64.const 4288)))

  (data (i32.const 4160) "data.txt")
  (data (i32.const 4224) "read failed")
  (data (i32.const 4288) "{\"ok\":true}")
)
