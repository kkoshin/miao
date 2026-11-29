# Config builder fixtures

- `subscription.sanitized.yaml` — synthetic Clash subscription used by
  `tests/config.rs`. All node names, servers, credentials and rules are fake.
- `build-config.reference.rb` — sanitized copy of
  `meow-headless/build-config.rb`, used only as the golden reference. The
  personal DIRECT rule was replaced with `example.test`; do not ship or run it
  at runtime.
- `expected-meow.yaml` — output of the reference builder for the fixture.

Regenerate the golden file after intentionally changing the reference:

```bash
cd crates/meow-service/tests/fixtures
MEOW=1 MEOW_LOG_LEVEL=warning /usr/bin/ruby \
  build-config.reference.rb subscription.sanitized.yaml expected-meow.yaml
```

The Rust test compares YAML semantically, not byte-for-byte, so formatting
differences between Ruby's Psych and Rust's serde-saphyr are expected.
