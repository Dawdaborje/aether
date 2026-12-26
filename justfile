web_dir := "web"
aether := "cargo run --bin aether --"

# Run the backend dev server (default)
default: dev-serve

# Run the backend server in development mode
dev-serve:
    {{aether}} --serve --verbose -l debug

# Run the dev server with a config file and app dir, reloading plugins when their source changes
dev-watch config="aether.toml" app_dir="app_dir":
    {{aether}} --serve --watch --config-file {{config}} --app-dir {{app_dir}} --verbose -l debug

# Bootstrap core DB: migrations + seeds + initial developer account
init:
    {{aether}} --init --verbose -l info

# Apply pending core migrations only
migrate:
    {{aether}} --migrate --verbose -l info

# Change a user's password, e.g. `just change-password admin new-secret path/to/aether.toml`
change-password username password config="aether.toml":
    {{aether}} --config-file {{quote(config)}} --change-password {{quote(username)}} --password {{quote(password)}} --verbose -l info

# Run the SvelteKit web app in development mode
dev-serve-web:
    cd {{web_dir}} && pnpm run dev

# Show the aether CLI help
help:
    {{aether}} --help

# Build both the frontend and app in release mode and install it, under another name if given: `just install ae`
install name="aether":
    ./scripts/install.sh --name {{quote(name)}}

# Build only the frontend (aether_web) in release mode
install-web:
    ./scripts/install.sh --web

# Build only the Rust app in release mode and install it, under another name if given: `just install-app ae`
install-app name="aether":
    ./scripts/install.sh --app --name {{quote(name)}}
