;; Component-model fixture: imports `realwor:plugin/host@0.1.0`, calls
;; `log(2, "hello from component")` and returns the static JSON output
;; `{"ok":true}`. Targets `world plugin` from wit/realwor-plugin.wit.
;;
;; A separate `$libc` core module owns the linear memory and `cabi_realloc`.
;; Lowered host imports that take or return strings need the canonical
;; `memory` option (and `realloc` for results, which the host allocates in
;; guest memory), and those must exist as core instances before `canon lower`,
;; so the main module imports the memory from `$libc` instead of defining it.
(component
  (import "realwor:plugin/host@0.1.0" (instance $host
    (export "log" (func (param "level" u8) (param "message" string)))
    (export "read-file" (func (param "path" string) (result (result string (error string)))))))
  (core module $libc
    (memory (export "memory") 32)
    (global $heap (mut i32) (i32.const 4096))
    (func (export "cabi_realloc")
          (param $old_ptr i32) (param $old_size i32) (param $align i32) (param $new_size i32)
          (result i32)
      (local $ptr i32)
      (if (i32.le_u (local.get $new_size) (local.get $old_size))
        (then (return (local.get $old_ptr))))
      (if (i32.eqz (local.get $align))
        (then (local.set $align (i32.const 1))))
      (local.set $ptr
        (i32.and
          (i32.add (global.get $heap) (i32.sub (local.get $align) (i32.const 1)))
          (i32.sub (i32.const 0) (local.get $align))))
      (global.set $heap (i32.add (local.get $ptr) (local.get $new_size)))
      (local.get $ptr)))
  (core instance $libc (instantiate $libc))
  (core func $log (canon lower (func $host "log")
    (memory (core memory $libc "memory"))))
  (core func $read_file (canon lower (func $host "read-file")
    (memory (core memory $libc "memory"))
    (realloc (core func $libc "cabi_realloc"))))
  (core instance $host_i
    (export "log" (func $log))
    (export "read-file" (func $read_file)))
  (core module $m
    (import "host" "log" (func $log (param i32 i32 i32)))
    (import "host" "read-file" (func $read_file (param i32 i32 i32)))
    (import "libc" "memory" (memory 1))
    (data (i32.const 0) "hello from component")
    (data (i32.const 64) "{\"ok\":true}")
    (func (export "run") (param $in_ptr i32) (param $in_len i32) (result i32)
      ;; log(level = 2 (info), "hello from component")
      (call $log (i32.const 2) (i32.const 0) (i32.const 20))
      ;; ok("{\"ok\":true}") in the return area at 512
      (i32.store (i32.const 512) (i32.const 0))
      (i32.store offset=4 (i32.const 512) (i32.const 64))
      (i32.store offset=8 (i32.const 512) (i32.const 11))
      (i32.const 512)))
  (core instance $i (instantiate $m
    (with "host" (instance $host_i))
    (with "libc" (instance $libc))))
  (func $run (param "input" string) (result (result string (error string)))
    (canon lift (core func $i "run")
      (memory (core memory $libc "memory"))
      (realloc (core func $libc "cabi_realloc"))))
  (export "run" (func $run))
)
