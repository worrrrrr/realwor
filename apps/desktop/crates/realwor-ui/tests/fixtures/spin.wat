;; Never returns: used to trigger fuel exhaustion or the epoch timeout.
(module
  (memory (export "memory") 1)

  (func (export "realwor_alloc") (param i32) (result i32)
    (i32.const 1024))

  (func (export "realwor_run") (param i32) (param i32) (result i64)
    (loop $forever
      (br $forever))
    (i64.const 0))
)
