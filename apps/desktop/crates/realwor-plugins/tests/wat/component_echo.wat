;; Component-model fixture: `run(input: string) -> result<string, string>` that
;; echoes its input back as `ok(input)`. No host imports at all.
;;
;; This is a real WebAssembly component (binary version header 0x0d 0x00 0x01
;; 0x00) written in the component text format and assembled by the `wat` crate.
;; The inner core module implements the canonical ABI by hand:
;;   * `cabi_realloc` is a tiny bump allocator used by the host to lower the
;;     input string into guest memory;
;;   * `run(in_ptr, in_len) -> retptr` writes the `result<string, string>`
;;     return value (`ok` discriminant 0, then string ptr/len) into a return
;;     area and returns its pointer (the canonical ABI for a lifted export
;;     whose results do not fit in one flat value);
;;   * `cabi_post_run` is not used: results point at guest memory that lives
;;     until the lifted call returns.
(component
  (core module $m
    (memory (export "memory") 32)
    (global $heap (mut i32) (i32.const 4096))
    (func (export "cabi_realloc")
          (param $old_ptr i32) (param $old_size i32) (param $align i32) (param $new_size i32)
          (result i32)
      (local $ptr i32)
      ;; Nothing is ever shrunk/freed and the host only allocates fresh blocks
      ;; for the lowered input string, so growing an existing block is not
      ;; needed here.
      (if (i32.le_u (local.get $new_size) (local.get $old_size))
        (then (return (local.get $old_ptr))))
      (if (i32.eqz (local.get $align))
        (then (local.set $align (i32.const 1))))
      (local.set $ptr
        (i32.and
          (i32.add (global.get $heap) (i32.sub (local.get $align) (i32.const 1)))
          (i32.sub (i32.const 0) (local.get $align))))
      (global.set $heap (i32.add (local.get $ptr) (local.get $new_size)))
      (local.get $ptr))
    (func (export "run") (param $in_ptr i32) (param $in_len i32) (result i32)
      ;; ok
      (i32.store (i32.const 512) (i32.const 0))
      ;; string payload: ptr, len (same bytes the host just lowered for input)
      (i32.store offset=4 (i32.const 512) (local.get $in_ptr))
      (i32.store offset=8 (i32.const 512) (local.get $in_len))
      (i32.const 512))
  )
  (core instance $i (instantiate $m))
  (func $run (param "input" string) (result (result string (error string)))
    (canon lift (core func $i "run")
      (memory (core memory $i "memory"))
      (realloc (core func $i "cabi_realloc"))))
  (export "run" (func $run))
)
