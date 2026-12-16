;; Grows memory by 100 pages; traps if the growth succeeds. Used to prove the
;; host memory cap is enforced (with a small cap growth fails and we return
;; {"ok":true}; with the default 64 MiB cap growth succeeds and we trap).
(module
  (memory (export "memory") 1)

  (func (export "realwor_alloc") (param i32) (result i32)
    (i32.const 1024))

  (func (export "realwor_run") (param i32) (param i32) (result i64)
    (if (i32.ge_s (memory.grow (i32.const 100)) (i32.const 0))
      (then (unreachable)))
    (i64.or (i64.shl (i64.const 11) (i64.const 32)) (i64.const 8192)))

  (data (i32.const 8192) "{\"ok\":true}")
)
