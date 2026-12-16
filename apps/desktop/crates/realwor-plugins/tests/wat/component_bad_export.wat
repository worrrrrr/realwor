;; Component-model fixture with the wrong ABI: it exports `run` as
;; `func() -> ()` instead of `func(input: string) -> result<string, string>`.
;; Must be rejected at load time with `PluginError::InvalidAbi`.
(component
  (core module $m
    (func (export "run")))
  (core instance $i (instantiate $m))
  (func $run (canon lift (core func $i "run")))
  (export "run" (func $run))
)
