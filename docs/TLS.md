# TLS for oxidized http_serve

## Summary

TLS support is **not built-in** to the `http_serve` runtime. The oxidized compiler uses no external crates in its runtime code, and implementing TLS from scratch is not feasible without third-party cryptography libraries.

## Recommended Setup: Reverse Proxy

The standard approach is to run `http_serve` behind a reverse proxy that handles TLS:

### nginx

```nginx
server {
    listen 443 ssl http2;
    server_name example.com;
    
    ssl_certificate /etc/ssl/certs/example.com.crt;
    ssl_certificate_key /etc/ssl/private/example.com.key;
    
    location / {
        proxy_pass http://127.0.0.1:8080;
        proxy_set_header Host $host;
        proxy_set_header X-Real-IP $remote_addr;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto $scheme;
    }
}
```

Run your `.ox` program on a non-privileged port (e.g., 8080), and nginx terminates TLS on port 443.

### Caddy

Caddy automatically obtains and renews ACME certificates:

```caddyfile
example.com {
    reverse_proxy 127.0.0.1:8080
}
```

### Apache

```apache
<VirtualHost *:443>
    ServerName example.com
    SSLEngine on
    SSLCertificateFile /etc/ssl/certs/example.com.crt
    SSLCertificateKeyFile /etc/ssl/private/example.com.key
    
    ProxyPreserveHost On
    ProxyPass / http://127.0.0.1:8080/
    ProxyPassReverse / http://127.0.0.1:8080/
</VirtualHost>
```

## Why Not Built-in?

1. **No external crates**: The oxidized runtime is embedded as Rust strings in source files, with no external dependencies. TLS libraries (rustls, OpenSSL, native OS APIs) are all external crates or system bindings.

2. **Complexity**: Implementing even a minimal TLS 1.2 client/server is ~5000 LOC. Certificate validation, cipher suites, and protocol state machines are error-prone and slow to maintain.

3. **Security**: Custom TLS implementations are a liability. Delegating to a battle-tested reverse proxy reduces the attack surface and maintenance burden.

4. **Operational simplicity**: Reverse proxies decouple HTTPS configuration from application code, making certificates easier to rotate and security policies easier to enforce across services.

## Client-Side HTTPS

To make HTTPS requests FROM your `.ox` code, use the `http_get` builtin with an HTTPS URL — it currently makes unencrypted HTTP requests, but can be extended to support TLS if a crate dependency is added in the future.

## Future

If a need arises, oxidized could:
- Add an optional dependency (e.g., `rustls`) for native HTTPS support.
- Add system-specific bindings (Windows SChannel, macOS SecureTransport) that don't require external crates.

For now, the reverse-proxy approach is the recommended, battle-tested solution.
