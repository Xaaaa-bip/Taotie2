use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};

use ws_core::crypto::{collect_machine_code, SecretBox};
use ws_generator::{find_processor, render_template, GeneratorService, Vars};
use ws_mcp::{McpConfig, McpContext};
use ws_server::{build_state, ServerConfig};

#[derive(Parser)]
#[command(name = "Taotie2 cli", version, about = "Taotie2 command line toolkit")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Render templates and patch placeholder-based loaders
    Gen {
        #[command(subcommand)]
        command: GenCommand,
    },
    /// Storage helpers
    Storage {
        #[command(subcommand)]
        command: StorageCommand,
    },
    /// Start the headless REST + WebSocket + Web UI server
    Serve {
        #[arg(long, default_value = "ws-next.db")]
        db: PathBuf,
        #[arg(long, default_value = "127.0.0.1")]
        bind: String,
        #[arg(long, default_value_t = 8088)]
        port: u16,
        /// Static bearer token (also enables auth)
        #[arg(long)]
        token: Option<String>,
        /// Require web user login (roles: admin/operator/viewer)
        #[arg(long)]
        require_auth: bool,
    },
    /// Start the MCP server (Streamable HTTP /mcp + legacy SSE)
    Mcp {
        #[arg(long, default_value = "ws-next.db")]
        db: PathBuf,
        #[arg(long, default_value = "127.0.0.1")]
        bind: String,
        #[arg(long, default_value_t = 9123)]
        port: u16,
        /// Static bearer token required for MCP endpoints
        #[arg(long)]
        token: Option<String>,
        /// Read-only mode: mutating tools are rejected
        #[arg(long)]
        read_only: bool,
        /// Allowed Host headers (repeatable; empty = any)
        #[arg(long = "allowed-host")]
        allowed_hosts: Vec<String>,
        /// Allowed Origin headers (repeatable; empty = any)
        #[arg(long = "allowed-origin")]
        allowed_origins: Vec<String>,
    },
    /// List utilities (codecs, processors, plugins)
    List {
        #[command(subcommand)]
        what: ListWhat,
    },
}

#[derive(Subcommand)]
enum ListWhat {
    Codecs,
    Processors,
    Plugins,
}

#[derive(Subcommand)]
enum GenCommand {
    /// Render a text template with {{var}} placeholders
    Render {
        template: PathBuf,
        #[arg(long = "var", value_name = "KEY=VALUE")]
        vars: Vec<String>,
        #[arg(long, short)]
        output: Option<PathBuf>,
        /// Optional processor id (jsp_escapes, aspx_unicode, php_const_include, ...)
        #[arg(long)]
        processor: Option<String>,
        /// Output filename used to pick processor extension (defaults to template file name)
        #[arg(long)]
        filename: Option<String>,
    },
    /// Patch placeholder strings inside a template/class/binary
    Patch {
        file: PathBuf,
        #[arg(long = "replace", value_name = "FROM=TO")]
        replaces: Vec<String>,
        #[arg(long, short)]
        output: Option<PathBuf>,
    },
    /// List available templates (defaults to workspace assets/templates)
    ListTemplates {
        #[arg(long)]
        assets_root: Option<PathBuf>,
    },
    /// Generate a self-contained wsnext single-file payload (inlined runtime + C2 profile / chain config)
    Wsnext {
        #[arg(long, default_value = "jsp")]
        container: String,
        #[arg(long, default_value = "xor")]
        req_chain: String,
        #[arg(long, default_value = "")]
        resp_chain: String,
        #[arg(long)]
        key: String,
        #[arg(long, default_value = "")]
        pass: String,
        /// Optional JSP application attribute key (defaults to a fresh random key)
        #[arg(long, default_value = "")]
        runtimekey: String,
        /// Optional C2 profile YAML file: bind its chains, staticVars keys and HTTP envelope into the payload
        #[arg(long)]
        profile: Option<PathBuf>,
        #[arg(long)]
        obfuscate: bool,
        /// Disable the default Java/JSP and C# obfuscation pass
        #[arg(long)]
        no_obfuscate: bool,
        /// C# obfuscation: disable string Base64 decoding wrapper
        #[arg(long)]
        no_csharp_strings: bool,
        /// C# obfuscation: disable identifier Unicode escapes
        #[arg(long)]
        no_csharp_identifiers: bool,
        /// C# obfuscation: insert invisible Unicode whitespace
        #[arg(long)]
        csharp_invisible: bool,
        /// C# obfuscation Unicode escape hex case: mixed|upper|lower
        #[arg(long, default_value = "mixed")]
        csharp_unicode_case: String,
        /// C# obfuscation: insert random comments
        #[arg(long)]
        csharp_comments: bool,
        #[arg(long)]
        processor: Option<String>,
        #[arg(long)]
        filename: Option<String>,
        #[arg(long, short)]
        output: Option<PathBuf>,
    },
    /// Generate a Java memory-shell class (or Base64) bound to a C2 profile
    Memshell {
        /// Container: tomcat|spring|jetty|undertow|glassfish|resin|weblogic|websphere|tongweb|bes|inforsuite
        #[arg(long, default_value = "tomcat")]
        container: String,
        /// Component: filter|servlet|listener|valve|controller|interceptor
        #[arg(long, default_value = "filter")]
        component: String,
        /// C2 profile YAML file used for request carrier / chains / response envelope
        #[arg(long)]
        profile: PathBuf,
        /// Communication key (falls back to profile staticVars)
        #[arg(long, default_value = "")]
        key: String,
        /// Bind key / password (falls back to profile staticVars)
        #[arg(long, default_value = "")]
        pass: String,
        /// Request URL path the memory shell listens on (defaults to profile uris[0])
        #[arg(long)]
        url_pattern: Option<String>,
        /// Filter/servlet/listener/valve name (defaults to a random realistic name)
        #[arg(long)]
        filter_name: Option<String>,
        /// Trigger request header key (defaults to a profile request header)
        #[arg(long)]
        header_key: Option<String>,
        /// Trigger request header value
        #[arg(long)]
        header_value: Option<String>,
        /// ServletContext attribute runtime key (defaults to a random key)
        #[arg(long)]
        runtime_key: Option<String>,
        /// Output format: class | base64
        #[arg(long, default_value = "class")]
        format: String,
        #[arg(long)]
        filename: Option<String>,
        #[arg(long, short)]
        output: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum StorageCommand {
    /// Create/migrate a ws-next SQLite database
    Init { db: PathBuf },
}

fn parse_pairs(items: &[String]) -> Result<Vec<(String, String)>> {
    let mut out = Vec::new();
    for item in items {
        let (k, v) = item
            .split_once('=')
            .with_context(|| format!("expected KEY=VALUE, got: {item}"))?;
        out.push((k.to_string(), v.to_string()));
    }
    Ok(out)
}

fn run_gen_render(
    template: &Path,
    vars: &[(String, String)],
    output: Option<&Path>,
    processor: Option<&str>,
    filename: Option<&str>,
) -> Result<()> {
    let text =
        fs::read_to_string(template).with_context(|| format!("read {}", template.display()))?;
    let mut v = Vars::new();
    for (k, val) in vars {
        v.insert(k.clone(), val.clone());
    }
    let rendered = render_template(&text, &v);
    let mut bytes = rendered.into_bytes();
    if let Some(proc_name) = processor {
        let fname = filename.map(|s| s.to_string()).unwrap_or_else(|| {
            template
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("output")
                .to_string()
        });
        let ext = fname.rsplit('.').next().unwrap_or("").to_string();
        if let Some(p) = find_processor(proc_name, &ext) {
            bytes = p.process(&bytes, &ext)?;
        } else {
            bail!("unknown processor: {proc_name}");
        }
    }
    match output {
        Some(p) => {
            fs::write(p, &bytes)?;
            println!("wrote {} ({} bytes)", p.display(), bytes.len());
        }
        None => print!("{}", String::from_utf8_lossy(&bytes)),
    }
    Ok(())
}

fn run_gen_patch(file: &Path, replaces: &[(String, String)], output: Option<&Path>) -> Result<()> {
    let data = fs::read(file).with_context(|| format!("read {}", file.display()))?;
    let mut svc = GeneratorService::new();
    svc.register_template("input", data);
    let out = svc.generate_bytes("input", replaces)?;
    let dest = output
        .map(Path::to_path_buf)
        .unwrap_or_else(|| file.with_extension("patched"));
    fs::write(&dest, &out)?;
    println!("wrote {} ({} bytes)", dest.display(), out.len());
    Ok(())
}

fn load_template_list(assets_root: Option<&Path>) -> Result<Vec<String>> {
    let svc = match assets_root {
        Some(dir) => {
            let mut svc = GeneratorService::new();
            svc.load_templates_dir(dir)
                .with_context(|| format!("load templates from {}", dir.display()))?;
            svc
        }
        None => {
            GeneratorService::load_workspace_assets().context("load workspace assets/templates")?
        }
    };
    Ok(svc
        .template_names()
        .into_iter()
        .map(str::to_string)
        .collect())
}

fn run_gen_list_templates(assets_root: Option<&Path>) -> Result<()> {
    for name in load_template_list(assets_root)? {
        println!("{name}");
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn run_gen_wsnext(
    container: &str,
    req_chain: &str,
    resp_chain: &str,
    key: &str,
    pass: &str,
    runtimekey: &str,
    profile: Option<&Path>,
    obfuscate: bool,
    processor: Option<&str>,
    csharp_opts: Option<&ws_generator::CSharpObfuscateOptions>,
    filename: Option<&str>,
    output: Option<&Path>,
) -> Result<()> {
    let svc = GeneratorService::load_workspace_assets()?;
    let out = if let Some(profile_path) = profile {
        let body = fs::read_to_string(profile_path)
            .with_context(|| format!("read profile {}", profile_path.display()))?;
        let name = profile_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("profile");
        let parsed = ws_traffic::C2Profile::parse(name, &body)?;
        svc.generate_wsnext_payload_profile(
            container,
            &parsed,
            key,
            pass,
            runtimekey,
            obfuscate,
            processor,
            csharp_opts,
            filename,
        )?
    } else {
        svc.generate_wsnext_payload(
            container,
            req_chain,
            resp_chain,
            key,
            pass,
            runtimekey,
            obfuscate,
            processor,
            csharp_opts,
            filename,
        )?
    };
    match output {
        Some(p) => {
            fs::write(p, &out.bytes)?;
            println!("wrote {} ({} bytes)", p.display(), out.bytes.len());
        }
        None => print!("{}", String::from_utf8_lossy(&out.bytes)),
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn run_gen_memshell(
    container: &str,
    component: &str,
    profile_path: &Path,
    key: &str,
    pass: &str,
    url_pattern: Option<&str>,
    filter_name: Option<&str>,
    header_key: Option<&str>,
    header_value: Option<&str>,
    runtime_key: Option<&str>,
    format: &str,
    filename: Option<&str>,
    output: Option<&Path>,
) -> Result<()> {
    let body = fs::read_to_string(profile_path)
        .with_context(|| format!("read profile {}", profile_path.display()))?;
    let name = profile_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("profile");
    let parsed = ws_traffic::C2Profile::parse(name, &body)?;
    let output_base64 = format.trim().eq_ignore_ascii_case("base64");
    let opts = ws_generator::JavaMemshellOptions {
        container: container.to_string(),
        component: component.to_string(),
        url_pattern: url_pattern.unwrap_or("").to_string(),
        filter_name: filter_name.unwrap_or("").to_string(),
        header_key: header_key.unwrap_or("").to_string(),
        header_value: header_value.unwrap_or("").to_string(),
        runtime_key: runtime_key.unwrap_or("").to_string(),
        output_base64,
    };
    let out = ws_generator::render_java_memshell(&parsed, key, pass, &opts, filename)?;
    match output {
        Some(p) => {
            fs::write(p, &out.bytes)?;
            println!(
                "wrote {} ({} bytes, {})",
                p.display(),
                out.bytes.len(),
                out.filename
            );
        }
        None => {
            if output_base64 {
                print!("{}", String::from_utf8_lossy(&out.bytes));
            } else {
                use std::io::Write as _;
                std::io::stdout().write_all(&out.bytes)?;
            }
        }
    }
    Ok(())
}

fn run_storage_init(db: &Path) -> Result<()> {
    let storage =
        ws_storage::Storage::open(db).with_context(|| format!("open {}", db.display()))?;
    println!(
        "initialized {} (schema_version={})",
        db.display(),
        storage.schema_version()?
    );
    Ok(())
}

fn local_vault() -> SecretBox {
    match collect_machine_code() {
        Some(mc) => SecretBox::from_machine_code(&mc).expect("vault key"),
        None => {
            eprintln!("warning: machine code unavailable, using fixed local vault key");
            SecretBox::from_machine_code("ws-next-local-machine").expect("vault key")
        }
    }
}

fn open_storage(db: &Path) -> Result<ws_storage::Storage> {
    ws_storage::Storage::open(db).with_context(|| format!("open {}", db.display()))
}

async fn run_serve(
    db: &Path,
    bind: &str,
    port: u16,
    token: Option<String>,
    require_auth: bool,
) -> Result<()> {
    let storage = open_storage(db)?;
    let vault = local_vault();
    let cfg = ServerConfig {
        bind: bind.to_string(),
        port,
        require_auth: require_auth || token.is_some(),
        api_token: token.clone(),
        ..Default::default()
    };
    let state = build_state(storage, vault, &cfg);
    println!(
        "ws-next web server listening on http://{bind}:{port} (db={}, auth={})",
        db.display(),
        cfg.require_auth
    );
    ws_server::serve(state, bind, port)
        .await
        .with_context(|| format!("serve on {bind}:{port}"))
}

async fn run_mcp(
    db: &Path,
    bind: &str,
    port: u16,
    token: Option<String>,
    read_only: bool,
    allowed_hosts: Vec<String>,
    allowed_origins: Vec<String>,
) -> Result<()> {
    let storage = open_storage(db)?;
    let vault = local_vault();
    let cfg = ServerConfig {
        require_auth: token.is_none(),
        api_token: None,
        ..Default::default()
    };
    let state = build_state(storage, vault, &cfg);
    let ctx = McpContext::new(
        state,
        McpConfig {
            bind: bind.to_string(),
            port,
            token,
            read_only,
            allowed_hosts,
            allowed_origins,
            ..Default::default()
        },
    );
    println!("ws-next MCP server listening on http://{bind}:{port}/mcp (read_only={read_only})");
    ws_mcp::serve(ctx, bind, port)
        .await
        .with_context(|| format!("serve mcp on {bind}:{port}"))
}

/// Entry point for the `Taotie2 cli <COMMAND>` subcommand tree.
///
/// `args` holds everything after the leading `cli` token.
pub fn run(args: &[String]) -> Result<()> {
    let cli =
        Cli::try_parse_from(std::iter::once("Taotie2 cli").chain(args.iter().map(String::as_str)))
            .unwrap_or_else(|e| e.exit());
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("build tokio runtime")?
        .block_on(run_cli(cli))
}

async fn run_cli(cli: Cli) -> Result<()> {
    match cli.command {
        Command::Gen { command } => match command {
            GenCommand::Render {
                template,
                vars,
                output,
                processor,
                filename,
            } => {
                let vars = parse_pairs(&vars)?;
                run_gen_render(
                    &template,
                    &vars,
                    output.as_deref(),
                    processor.as_deref(),
                    filename.as_deref(),
                )
            }
            GenCommand::Patch {
                file,
                replaces,
                output,
            } => {
                let replaces = parse_pairs(&replaces)?;
                run_gen_patch(&file, &replaces, output.as_deref())
            }
            GenCommand::ListTemplates { assets_root } => {
                run_gen_list_templates(assets_root.as_deref())
            }
            GenCommand::Wsnext {
                container,
                req_chain,
                resp_chain,
                key,
                pass,
                runtimekey,
                profile,
                obfuscate,
                no_obfuscate,
                no_csharp_strings,
                no_csharp_identifiers,
                csharp_invisible,
                csharp_unicode_case,
                csharp_comments,
                processor,
                filename,
                output,
            } => {
                let obfuscate = obfuscate || !no_obfuscate;
                let csharp_opts = if obfuscate {
                    let case = match csharp_unicode_case.to_ascii_lowercase().as_str() {
                        "upper" => ws_generator::CSharpUnicodeCase::Upper,
                        "lower" => ws_generator::CSharpUnicodeCase::Lower,
                        _ => ws_generator::CSharpUnicodeCase::Mixed,
                    };
                    Some(ws_generator::CSharpObfuscateOptions {
                        strings: !no_csharp_strings,
                        identifiers: !no_csharp_identifiers,
                        invisible: csharp_invisible,
                        unicode_case: case,
                        comments: csharp_comments,
                    })
                } else {
                    None
                };
                let resp = if resp_chain.trim().is_empty() {
                    req_chain.clone()
                } else {
                    resp_chain
                };
                run_gen_wsnext(
                    &container,
                    &req_chain,
                    &resp,
                    &key,
                    &pass,
                    &runtimekey,
                    profile.as_deref(),
                    obfuscate,
                    processor.as_deref(),
                    csharp_opts.as_ref(),
                    filename.as_deref(),
                    output.as_deref(),
                )
            }
            GenCommand::Memshell {
                container,
                component,
                profile,
                key,
                pass,
                url_pattern,
                filter_name,
                header_key,
                header_value,
                runtime_key,
                format,
                filename,
                output,
            } => run_gen_memshell(
                &container,
                &component,
                &profile,
                &key,
                &pass,
                url_pattern.as_deref(),
                filter_name.as_deref(),
                header_key.as_deref(),
                header_value.as_deref(),
                runtime_key.as_deref(),
                &format,
                filename.as_deref(),
                output.as_deref(),
            ),
        },
        Command::Storage { command } => match command {
            StorageCommand::Init { db } => run_storage_init(&db),
        },
        Command::Serve {
            db,
            bind,
            port,
            token,
            require_auth,
        } => run_serve(&db, &bind, port, token, require_auth).await,
        Command::Mcp {
            db,
            bind,
            port,
            token,
            read_only,
            allowed_hosts,
            allowed_origins,
        } => {
            run_mcp(
                &db,
                &bind,
                port,
                token,
                read_only,
                allowed_hosts,
                allowed_origins,
            )
            .await
        }
        Command::List { what } => {
            match what {
                ListWhat::Codecs => {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(ws_traffic::codec_names())?
                    );
                }
                ListWhat::Processors => {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(ws_generator::processor_names())?
                    );
                }
                ListWhat::Plugins => {
                    let reg = ws_plugin::PluginRegistry::with_builtins();
                    println!("{}", serde_json::to_string_pretty(&reg.list())?);
                }
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gen_list_templates_cli_parses_default_and_custom_root() {
        let cli = Cli::try_parse_from(["Taotie2", "gen", "list-templates"]).unwrap();
        match cli.command {
            Command::Gen {
                command: GenCommand::ListTemplates { assets_root },
            } => assert!(assets_root.is_none()),
            _ => panic!("expected GenCommand::ListTemplates"),
        }

        let cli = Cli::try_parse_from([
            "Taotie2",
            "gen",
            "list-templates",
            "--assets-root",
            "custom/templates",
        ])
        .unwrap();
        match cli.command {
            Command::Gen {
                command: GenCommand::ListTemplates { assets_root },
            } => assert_eq!(assets_root, Some(PathBuf::from("custom/templates"))),
            _ => panic!("expected GenCommand::ListTemplates"),
        }

        let names = load_template_list(None).unwrap();
        assert_eq!(
            names,
            vec![
                "wsnext/csharp/payload.tpl".to_string(),
                "wsnext/java/memshell/payload.tpl".to_string(),
                "wsnext/java/payload.tpl".to_string(),
                "wsnext/net_core/payload.tpl".to_string(),
                "wsnext/nodejs/payload.tpl".to_string()
            ]
        );
    }
}
