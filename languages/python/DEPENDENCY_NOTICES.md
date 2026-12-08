# Python source notices

The production semantic implementation is independently assembled around the
public behavior and reviewed producer boundaries of Pyrefly 1.4.1, commit
`b726cd5f45eec1443e0f224dedd1dd45dcfb1a5d`. The parser, AST, and text-size
crates come from Ruff. [Dependency declarations](Cargo.toml)

Pyrefly's MIT copyright and permission notice is reproduced in
[PYREFLY-LICENSE.txt](PYREFLY-LICENSE.txt).

The finite library declaration catalog is based on typeshed commit
`a7bcce8b6df32dd85dc31691cef30af61e7b1371`, also used by Pyrefly 1.4.1.
Its Apache-2.0 license is reproduced in
[TYPESHED-LICENSE.txt](TYPESHED-LICENSE.txt). The [Pyrefly pin](../../tests/reference/python/pyrefly.pin.json) identifies
the reference server used to verify the catalog.
The typeshed source tree and Pyrefly server are oracle inputs, not runtime dependencies.

The [queue fixture](tests/inputs/queue.py) is an unmodified copy of
[CPython v3.15.0 Lib/queue.py](https://github.com/python/cpython/blob/v3.15.0/Lib/queue.py).
Its SHA-256 is `5c2a0057e95a12f5de3e5c7d3f8de747eaea7139a5eb64626f185d93f48f8b79`.
The [CPython license](CPYTHON-LICENSE.txt) accompanies this input.
