# Deploying oxidized

This guide covers running an oxidized backend in production on Windows.

## Quick Start

Build your oxidized program once:

```bash
oxidized build app.ox -o app.rs
rustc app.rs -o app.exe -O
```

Run it manually to test:

```bash
.\app.exe
```

For a real deployment, read on.

## Architecture

An `oxidized run` program is **not** a long-lived server in the traditional sense:
- It binds to `127.0.0.1` only (not `0.0.0.0`). This is by design: you should **always** run it behind a reverse proxy.
- When the `oxidized` wrapper is killed (e.g., `taskkill /F`), the child process is automatically killed via Windows Job Objects (the wrapper won't exit cleanly until the child does).
- No built-in TLS, keep-alive, or request logging to file yet (see Limitations).

## Reverse Proxy Setup with Caddy

Caddy is a minimal, well-maintained reverse proxy that handles:
- Automatic HTTPS with Let's Encrypt
- Gzip compression
- Security headers (HSTS, CSP, etc.)
- Request/response logging
- Simple configuration

### Installation

[Download Caddy](https://caddyserver.com/download) or use a package manager.

### Caddyfile Example

Create `Caddyfile` in your deployment directory. A ready-to-use example is in [`deploy/Caddyfile`](../deploy/Caddyfile):

```caddy
# Replace `app.example.com` with your actual domain
app.example.com {
    # Reverse proxy to the oxidized backend on localhost
    reverse_proxy 127.0.0.1:8888 {
        # Keep connections alive to the backend (optional)
        header_up Connection ""
    }
    
    # Automatically enable gzip for text-like responses
    encode gzip
    
    # Security headers
    header {
        # Prevent clickjacking
        X-Frame-Options "DENY"
        # Enable MIME-type sniffing protection
        X-Content-Type-Options "nosniff"
        # Enable XSS protection in older browsers
        X-XSS-Protection "1; mode=block"
        # Require HTTPS on future visits
        Strict-Transport-Security "max-age=31536000; includeSubDomains"
    }
    
    # (Optional) Log all requests to a file
    log {
        output file /var/log/caddy/app.log
    }
}
```

Start Caddy:

```bash
caddy run
```

Caddy will automatically fetch an HTTPS certificate from Let's Encrypt and stay in the foreground. To run in the background or as a service, see the [Caddy manual](https://caddyserver.com/docs/running).

## Running oxidized as a Windows Service

### Using Task Scheduler (recommended for simple cases)

Create a scheduled task that runs your oxidized program on startup:

```cmd
schtasks /create /tn oxidized-app /tr "C:\path\to\app.exe" /sc onstart /ru SYSTEM
```

To verify the task was created:

```cmd
schtasks /query /tn oxidized-app
```

To delete the task:

```cmd
schtasks /delete /tn oxidized-app /f
```

#### Example: Full Task Scheduler Setup

```cmd
REM Create a task that runs app.exe on system startup
schtasks /create ^
  /tn "oxidized-app" ^
  /tr "C:\deployments\app\app.exe" ^
  /sc onstart ^
  /ru SYSTEM ^
  /f

REM Start the task immediately (optional)
schtasks /run /tn oxidized-app

REM View running tasks
tasklist /v | findstr oxidized-app

REM Stop the task
taskkill /IM app.exe /F

REM Delete when done
schtasks /delete /tn oxidized-app /f
```

### Log Output

If your program calls `print()`, its output goes to stdout, which Task Scheduler captures in the Windows Event Log (Application log, source "Scheduled Task"). You can view it in **Event Viewer** → **Windows Logs** → **Application**, or via PowerShell:

```powershell
Get-EventLog -LogName Application -Source "Scheduled Task" -Newest 10
```

For persistent logs, redirect stdout to a file:

```cmd
schtasks /create /tn oxidized-app /tr "C:\app\app.exe > C:\app\logs\output.log 2>&1" /sc onstart /ru SYSTEM
```

## Performance: Build Once, Run Many

Each `oxidized run` compiles the `.ox` file to Rust and then runs `rustc`. For a medium-sized program, this takes 5–10 seconds:
- **oxidized transpile**: ~100 ms
- **rustc compile**: ~5 s (debug); ~20 s (release, if you add `-O`)

**In production, always use precompiled binaries:**

```bash
# One-time build
rustc app.rs -o app.exe -O

# Then run the binary, not `oxidized run`
.\app.exe
```

This eliminates the compile overhead on every invocation.

## File Permissions and Data

### Where Your Program's Data Lives

- **Relative paths** (e.g., `"data.json"`) are resolved relative to the **current working directory** of the process, not the executable's location. Make sure you `cd` to the right directory before running, or use absolute paths.
- **Absolute paths** work anywhere: `"C:/deployments/app/data.json"`.
- **Temp files** can go to `std::env::temp_dir()` (e.g., `C:\Users\<User>\AppData\Local\Temp`).

### File Permissions (for SYSTEM user)

If you run the task as `SYSTEM`, remember:
- It has broad permissions but can't access user home directories (`C:\Users\<User>\...`).
- Use a shared location like `C:\ProgramData\oxidized-app\` or `C:\deployments\app\`.
- Set appropriate NTFS permissions so the SYSTEM account can read/write.

Example:

```cmd
mkdir C:\ProgramData\oxidized-app\
icacls C:\ProgramData\oxidized-app\ /grant "NT AUTHORITY\SYSTEM":F
```

## Limitations (Not Yet Implemented)

oxidized does **not yet** provide:

- **TLS/HTTPS**: No server-side TLS support. Always use a reverse proxy (Caddy, nginx, etc.) to add HTTPS.
- **Keep-alive**: `http_serve` sends `Connection: close` after each response. For many concurrent clients, overhead may be noticeable. Use a thread pool (`http_serve_pool`) for better throughput on multi-core systems.
- **Request Logging to File**: `print()` writes to stdout; capture that with your reverse proxy or shell redirect. Built-in file logging is not available yet.
- **Rate Limiting**: No built-in rate limiting at the HTTP layer. Implement it in oxidized code or in your reverse proxy.
- **Graceful Shutdown**: No signal handler for orderly shutdown. Send a request to trigger `exit()` in your handler, or use `taskkill` (which will kill the process immediately).

## Example: Complete Deployment

Directory structure:

```
C:\deployments\oxidized-app\
  app.exe               # precompiled binary
  Caddyfile             # reverse proxy config
  data\                 # data directory
    config.json
    db.sqlite
```

### Step 1: Build

```bash
cd C:\deployments\oxidized-app
rustc app.rs -o app.exe -O
```

### Step 2: Set Up Data Directory

```cmd
mkdir C:\deployments\oxidized-app\data
icacls C:\deployments\oxidized-app\data /grant "NT AUTHORITY\SYSTEM":F
```

### Step 3: Create Caddyfile

```caddy
app.example.com {
    reverse_proxy 127.0.0.1:9000
    encode gzip
    header {
        Strict-Transport-Security "max-age=31536000"
        X-Frame-Options "DENY"
    }
}
```

### Step 4: Run Caddy and the App

In two separate terminals (or as scheduled tasks):

**Terminal 1 (Caddy):**

```cmd
cd C:\deployments\oxidized-app
caddy run
```

**Terminal 2 (App):**

```cmd
cd C:\deployments\oxidized-app
.\app.exe
```

Now `https://app.example.com` is routed to your oxidized backend with automatic HTTPS.

## Monitoring

### Check if the App is Running

```cmd
tasklist | findstr app.exe
```

### Check if It's Listening

```cmd
netstat -ano | findstr :8888
```

(Replace `8888` with your actual port.)

### Kill the App

```cmd
taskkill /IM app.exe /F
```

Or, if it's running in a Task Scheduler task:

```cmd
schtasks /end /tn oxidized-app
```

## See Also

- [README.md](../README.md) — Language features and `oxidized` CLI reference.
- [Caddy Documentation](https://caddyserver.com/docs/) — Reverse proxy setup, TLS, advanced routing.
- Windows [schtasks documentation](https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/schtasks).
