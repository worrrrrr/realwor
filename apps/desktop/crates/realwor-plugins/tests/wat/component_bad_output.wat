;; Component-model fixture: `run` returns `ok("not json")`, which is not a
;; valid JSON output document.
(component
  (core module $m
    (memory (export "memory") 1)
    (data (i32.const 0) "not json")
    (func (export "cabi_realloc") (param i32 i32 i32 i32) (result i32)
      (i32.const 1024))
    (func (export "run") (param i32 i32) (result i32)
      (i32.store (i32.const 512) (i32.const 0))
      (i32.store offset=4 (i32.const 512) (i32.const 0))
      (i32.store offset=8 (i32.const 512) (i32.const 8))
      (i32.const 512)))
  (core instance $i (instantiate $m))
  (func $run (param "input" string) (result (result string (error string)))
    (canon lift (core func $i "run")
      (memory (core memory $i "memory"))
      (realloc (core func $i "cabi_realloc"))))
  (export "run" (func $run))
)
