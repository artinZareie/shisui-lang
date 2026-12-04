# Shisui

The name Shisui is tribute to the anime character "Loulan (a.k.a Shisui)" from "The Apothecary Diaries"—Hyūganatsu.

![Shisui Logo](images/shisui.png)

---

## Introduction

**Shisui** is a purely functional, statically typed programming language with immutable-only variables, type inference, arbitrary-precision integers, and first-class compiler-level **Automatic Differentiation (AD)**.

---

## Quick Start

Clone the repository:

```bash
git clone https://github.com/artinZareie/shisui-lang
```

Then you will be able to run shisui code from the examples folder, or enter the interactive mode.

```bash
cargo run -- ./examples/newton_method.shi

# Launch the interactive REPL
cargo run
```

Here's an example of Newton's method for finding the value of π:

```shisui
newton(f, fp, x0) =
    let fx = f(x0)
    in if abs(fx) < 0.00001
       then x0
       else newton(f, fp, x0 - fx / fp(x0))

output = newton(sin, df(sin, x), 2.0)   # ≈ 3.14159265
```

---

## Language Specification

For more information, please see [our wiki](https://github.com/artinZareie/shisui-lang/wiki).

---

## Contributing & License

Contributions, bug reports, and ideas are welcome! See [CONTRIBUTING.md](CONTRIBUTING.md) and our [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md) (Will be added soon, they're not here yet, so change as you wish for now). You can always enter a pull request and I will review it ASAP.

## Licensing

Shisui is licensed under the [MIT License](LICENSE).

**Notice:** The project logo (`images/shisui.png`) was generated using a genetic-algorithm polygon approximation inspired by the anime *The Apothecary Diaries*. Accordingly, this asset is **excluded from the MIT License** and may not be separately reused, modified, or redistributed outside of the official Shisui repository and installers.
