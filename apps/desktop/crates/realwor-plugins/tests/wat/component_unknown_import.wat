;; Component-model fixture that imports an interface outside `world plugin`
;; (a WASI import). Must be rejected at load time with
;; `PluginError::UnsupportedImport`; the host never links WASI.
(component
  (import "wasi:cli/environment@0.2.0" (instance $env
    (export "get-environment" (func (result (list (tuple string string))))))))
