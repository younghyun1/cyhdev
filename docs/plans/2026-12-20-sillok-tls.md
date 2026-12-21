# Sillok TLS routing

## Handoff

Complete on 2026-12-20. The existing HTTPS listener passes connections for one exact server name to a private Unix socket. The site continues terminating its own traffic and keeps its original peer addresses.

Checkout is `main` at implementation commit `7a54321d`. Only this handoff and the plan index changed afterward. There are no HTTP contract or database changes.

## Implementation and checks

1. Leave the listener unchanged when the socket setting is absent. Keep client admission and TCP_NODELAY ahead of routing. Parse the bounded TLS ClientHello with rustls. Return all consumed bytes to the normal listener or forward them unmodified to the local relay. Reject a failed relay connection without retrying against the website.
2. Test fragmented records, the exact hostname, normal traffic, malformed input, concurrency limits and a missing socket. Run the workspace formatting, Clippy and unit gates. Verify the two TLS identities and the existing HTTP redirect before and after activation.
3. Stage the relay and its private database. Preserve the previous website executable and configuration. Check the new executable on the target, enable the route during a controlled restart, and start the relay with its own certificate. Roll back if the site or the relay fails verification.

The optional route is implemented in `rust-be-template/src/init/sillok_tls.rs`. The unchanged listener path, relay path and admission limits are described in [HTTPS transport](../architecture/be/https-transport.md). The SMTP test fixture now selects the existing Rustls provider explicitly to clear a workspace lint.

`cargo test --locked -p rust-be-template --lib sillok_tls` passed all three tests. `cargo xtask fmt`, `cargo xtask clippy` and `cargo xtask unit` passed with 952 tests and 91 ignored. The frontend, database and HTTP contract are unchanged. Their integration and generation checks were out of scope.

The first optimized build linked the workstation's AWS-LC shared object. The deployed build linked AWS-LC statically, passed `ldd` on the target and retained the existing website's frontend assets. The build used full LTO without PGO or BOLT.

After the controlled restart, both HTTP origins returned 308 with the correct HTTPS host. `curl --http2` and `cmp` confirmed byte-identical homepage HTML, asset manifest, initial JavaScript and CSS on the original site. The relay returned 204 on `/health/ready` and 200 on `/` and `/signin/`. `openssl s_client` verified the separate certificate and negotiated TLS 1.3 with X25519MLKEM768. An authenticated desktop connection completed the initial upload. The original executable and configuration remain available for rollback. No routing work remains.
