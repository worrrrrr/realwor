;; Component-model fixture used to prove the host memory cap applies to the
;; component's inner core module: `run` grows its memory by 100 pages and traps
;; if the growth succeeds. With the default 64 MiB cap the growth succeeds and
;; the call traps; with a small cap the growth fails and `{"ok":true}` is
;; returned.
(component
  (core module $m
    (memory (export "memory") 1)
    (data (i32.const 0) "{\"ok\":true}")
    (func (export "cabi_realloc") (param i32 i32 i32 i32) (result i32)
      (i32.const 1024))
    (func (export "run") (param i32 i32) (result i32)
      (if (i32.ge_s (memory.grow (i32.const 100)) (i32.const 0))
        (then (unreachable)))
      (i32.store (i32.const 512) (i32.const 0))
      (i32.store offset=4 (i32.const 512) (i32.const 0))
      (i32.store offset=8 (i32.const 512) (i32.const 11))
      (i32.const 512)))
  (core instance $i (instantiate $m))
  (func $run (param "input" string) (result (result string (error string)))
    (canon lift (core func $i "run")
      (memory (core memory $i "memory"))
      (realloc (core func $i "cabi_realloc"))))
  (export "run" (func $run))
)
