# Reporting a security or data-integrity issue

Contact contact@lunyn.com privately with the revision, compiler, target, input boundary and a minimal synthetic reproducer. Avoid sending licensed market data, credentials, keys or private captures. Report the first unexpected byte offset, message type and expected outcome where possible. Withhold sensitive details from public issues until a fix is available.

The parser consumes untrusted bytes. It does not provide encryption, authenticate market data or recover missing packets on its own. Use trusted transport configuration and verified checkpoints. Keep command-line reference tools and development dependencies separate from live feed handling.

When triaging, reproduce against the supplied revision and current maintained source. Preserve a synthetic regression, document affected versions, retest the fix and publish a correction with the release.
