;; Claims an output of 16 MiB without touching memory; the host must reject the
;; length before reading it.
(module
  (memory (export "memory") 1)

  (func (export "realwor_alloc") (param i32) (result i32)
    (i32.const 1024))

  (func (export "realwor_run") (param i32) (param i32) (result i64)
    (i64.or (i64.shl (i64.const 16777215) (i64.const 32)) (i64.const 0)))
)
