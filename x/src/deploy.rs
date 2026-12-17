//! `x deploy`: puts a built app on a Linux server over ssh and keeps it running.
//!
//! One ssh connection does everything: the app's binary goes up on ssh's input and a shell script
//! (below) puts it in place, keeps the previous binary for a rollback, writes the settings file once,
//! (re)starts the app as a systemd service (a user service, or a background process, where it can't),
//! and waits for `/_x/health` to answer. If the new version doesn't answer, the previous one is put back.

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};

#[derive(Debug, PartialEq)]
pub struct Target {
    pub user: Option<String>,
    pub host: String,
    pub port: Option<u16>,
    /// The folder on the server: the app's binary, settings, database and files go there.
    pub dir: Option<String>,
}

/// `ssh://[user@]host[:port][/folder]`, or `[user@]host` with an `@`.
pub fn parse_target(s: &str) -> Result<Target, String> {
    let bad = || format!("'{}' is not a server: give ssh://user@host, with :port and /folder if needed", s);
    let rest = match s.strip_prefix("ssh://") {
        Some(r) => r,
        None if s.contains('@') && !s.contains('/') && !s.contains('\\') => s,
        None => return Err(bad()),
    };
    let (auth, path) = match rest.find('/') {
        Some(i) => (&rest[..i], Some(&rest[i..])),
        None => (rest, None),
    };
    let (user, hostport) = match auth.rfind('@') {
        Some(i) => (Some(auth[..i].to_string()), &auth[i + 1..]),
        None => (None, auth),
    };
    let (host, port) = if let Some(h) = hostport.strip_prefix('[') {
        // [v6 address]:port
        let end = h.find(']').ok_or_else(bad)?;
        let port = h[end + 1..].strip_prefix(':');
        (h[..end].to_string(), port)
    } else {
        match hostport.rfind(':') {
            Some(i) => (hostport[..i].to_string(), Some(&hostport[i + 1..])),
            None => (hostport.to_string(), None),
        }
    };
    let port = match port {
        Some(p) => Some(p.parse::<u16>().map_err(|_| bad())?),
        None => None,
    };
    if host.is_empty() || user.as_deref() == Some("") || host.chars().any(|c| c.is_whitespace() || c == '\'' || c == '"') {
        return Err(bad());
    }
    // ssh://host/srv/app is /srv/app; ssh://host/~/apps/app is in the home folder
    let dir = path.map(|p| if p.starts_with("/~") { p[1..].to_string() } else { p.to_string() }).filter(|p| p != "/");
    Ok(Target { user, host, port, dir })
}

pub fn looks_like_target(s: &str) -> bool {
    s.starts_with("ssh://") || (s.contains('@') && !Path::new(s).exists())
}

/// A name the server can use for files, the service and its user.
pub fn safe_name(app: &str) -> String {
    let mut s: String = app.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    s = s.trim_matches('-').to_string();
    s.truncate(28);
    if s.is_empty() {
        "app".into()
    } else {
        s
    }
}

/// POSIX shell single quotes.
pub fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

pub struct Plan {
    pub app: String,
    pub dir: Option<String>,
    pub port: Option<u16>,
    pub rollback: bool,
}

/// The script the server runs. Its last line of output is `x-deploy port=N` for the caller.
pub fn script(p: &Plan) -> String {
    let head = format!(
        "app={}\ndir={}\nport={}\naction={}\n",
        quote(&p.app),
        quote(p.dir.as_deref().unwrap_or("")),
        quote(&p.port.map(|n| n.to_string()).unwrap_or_default()),
        if p.rollback { "rollback" } else { "deploy" }
    );
    format!("set -e\n{}{}", head, SCRIPT)
}

const SCRIPT: &str = r#"say() { printf '%s\n' "x deploy: $*"; }
fail() { printf '%s\n' "x deploy: $*" >&2; exit 1; }
if [ -z "$dir" ]; then
  if [ "$(id -u)" = 0 ]; then dir=/srv/$app; else dir=$HOME/$app; fi
fi
case "$dir" in "~") dir=$HOME ;; "~/"*) dir=$HOME/${dir#"~/"} ;; esac
if [ "$(id -u)" = 0 ]; then sudo=
elif command -v sudo >/dev/null 2>&1 && sudo -n true 2>/dev/null; then sudo="sudo -n"
else sudo=no; fi
unit=x-$app

if [ "$action" = deploy ]; then
  mkdir -p "$dir"
  cd "$dir"
  cat > "$app.new"
  chmod 755 "$app.new"
  if ! ./"$app.new" --version >/dev/null 2>&1; then
    rm -f "$app.new"
    fail "the app doesn't run on this server ($(uname -sm)): x builds it for Linux on x86-64"
  fi
  if [ -f "$app" ]; then cp -p "$app" "$app.prev"; fi
  mv -f "$app.new" "$app"
  if [ ! -f env ]; then
    printf '# settings for %s: one NAME=value per line (DATABASE_URL, X_URL, X_KEY, config values)\nPORT=%s\n' "$app" "${port:-8080}" > env
    chmod 600 env
  elif [ -n "$port" ]; then
    if grep -q '^PORT=' env; then
      sed "s/^PORT=.*/PORT=$port/" env > env.tmp && cat env.tmp > env && rm -f env.tmp
    else
      printf 'PORT=%s\n' "$port" >> env
    fi
  fi
else
  cd "$dir" 2>/dev/null || fail "there is no $dir on this server"
  [ -f "$app.prev" ] || fail "there is no earlier version in $dir"
  mv -f "$app" "$app.tmp" && mv -f "$app.prev" "$app" && mv -f "$app.tmp" "$app.prev"
fi
port=$(sed -n 's/^PORT=//p' env | tail -n 1)
port=${port:-8080}

unit_file() {
  printf '%s\n' "[Unit]" "Description=$app (an X app)" "After=network-online.target" "Wants=network-online.target" "" \
    "[Service]" "$1" "WorkingDirectory=$dir" "EnvironmentFile=$dir/env" "ExecStart=$dir/$app" \
    "Restart=always" "RestartSec=2" "$2" "" "[Install]" "WantedBy=$3"
}

start() {
  note=
  if [ "$sudo" != no ] && [ -d /run/systemd/system ]; then
    user=$(id -un)
    if [ "$user" = root ]; then
      # a root login runs the app as a user of its own
      user=$unit
      if ! id "$user" >/dev/null 2>&1; then
        useradd --system --no-create-home --home-dir "$dir" --shell /usr/sbin/nologin "$user" 2>/dev/null ||
          adduser -S -D -H -h "$dir" "$user" >/dev/null 2>&1 || user=root
      fi
      if [ "$user" != root ]; then chown -R "$user" "$dir"; fi
    fi
    caps=
    if [ "$port" -lt 1024 ]; then caps=AmbientCapabilities=CAP_NET_BIND_SERVICE; fi
    if command -v getenforce >/dev/null 2>&1 && [ "$(getenforce)" = Enforcing ]; then
      $sudo chcon -t bin_t "$dir/$app" 2>/dev/null || true
    fi
    unit_file "User=$user" "$caps" multi-user.target | $sudo tee "/etc/systemd/system/$unit.service" >/dev/null
    $sudo systemctl daemon-reload
    $sudo systemctl enable "$unit" >/dev/null 2>&1 || true
    $sudo systemctl restart "$unit"
    restarts=$($sudo systemctl show -p NRestarts --value "$unit" 2>/dev/null) || restarts=
    how="systemd service $unit"
    logs="${sudo:+sudo }journalctl -u $unit -n 30 --no-pager"
  elif [ -d /run/systemd/system ] && systemctl --user show-environment >/dev/null 2>&1; then
    mkdir -p "$HOME/.config/systemd/user"
    unit_file "" "" default.target > "$HOME/.config/systemd/user/$unit.service"
    systemctl --user daemon-reload
    systemctl --user enable "$unit" >/dev/null 2>&1 || true
    systemctl --user restart "$unit"
    restarts=$(systemctl --user show -p NRestarts --value "$unit" 2>/dev/null) || restarts=
    how="user service $unit"
    logs="journalctl --user -u $unit -n 30 --no-pager"
    if [ "$(loginctl show-user "$(id -un)" -p Linger --value 2>/dev/null)" != yes ]; then
      note="it stops when you log out, and doesn't start after a reboot, until an admin runs: sudo loginctl enable-linger $(id -un)"
    fi
  else
    if [ -f "$app.pid" ]; then
      kill "$(cat "$app.pid")" 2>/dev/null || true
      sleep 1
    fi
    (set -a; . ./env; set +a; exec nohup ./"$app" >> "$app.log" 2>&1 < /dev/null) &
    echo $! > "$app.pid"
    how="background process $(cat "$app.pid")"
    logs="tail -n 30 $dir/$app.log"
    note="it won't start again after a reboot: this server has no systemd"
  fi
}

# the app stopped: systemd restarted it, or its process is gone
gone() {
  case "$how" in
    systemd*) n=$($sudo systemctl show -p NRestarts --value "$unit" 2>/dev/null) || return 1 ;;
    user*) n=$(systemctl --user show -p NRestarts --value "$unit" 2>/dev/null) || return 1 ;;
    *)
      p=$(cat "$app.pid" 2>/dev/null) || return 0
      kill -0 "$p" 2>/dev/null || return 0
      if [ -r "/proc/$p/status" ] && grep -q '^State:[[:space:]]*Z' "/proc/$p/status"; then return 0; fi
      return 1 ;;
  esac
  case "$n$restarts" in *[!0-9]*) return 1 ;; esac
  [ -n "$n" ] && [ -n "$restarts" ] && [ "$n" -gt "$restarts" ]
}

answers() {
  i=0
  while [ $i -lt 20 ]; do
    i=$((i + 1))
    sleep 1
    if command -v curl >/dev/null 2>&1; then
      code=$(curl -s -o /dev/null -m 5 -w '%{http_code}' "http://127.0.0.1:$port/_x/health" 2>/dev/null) || code=000
    elif command -v wget >/dev/null 2>&1; then
      if wget -q -T 5 -O /dev/null "http://127.0.0.1:$port/_x/health" 2>/dev/null; then code=200; else code=000; fi
    else
      return 2
    fi
    if [ "$code" = 200 ]; then return 0; fi
    if gone; then return 1; fi
  done
  return 1
}

start
st=0
answers || st=$?
if [ $st = 1 ]; then
  say "$app did not answer on port $port. Its last lines:" >&2
  sh -c "$logs" >&2 || true
  if [ "$action" = deploy ] && [ -f "$app.prev" ]; then
    mv -f "$app" "$app.failed"
    mv -f "$app.prev" "$app"
    start
    if answers; then
      fail "the earlier version is back and running; the new one is $dir/$app.failed"
    fi
    fail "the earlier version is back but doesn't answer either"
  fi
  exit 1
fi
if [ $st = 2 ]; then say "$app started ($how); this server has no curl or wget to check that it answers"
else say "$app answers on port $port ($how)"; fi
if [ -n "$note" ]; then say "note: $note"; fi
say "folder: $dir (settings in env); logs: $logs"
echo "x-deploy port=$port"
"#;

/// The ssh command line, without the remote command.
pub fn ssh_args(t: &Target) -> Vec<String> {
    let mut a = vec!["-o".to_string(), "ServerAliveInterval=30".to_string()];
    if let Some(p) = t.port {
        a.push("-p".into());
        a.push(p.to_string());
    }
    a.push(match &t.user {
        Some(u) => format!("{}@{}", u, t.host),
        None => t.host.clone(),
    });
    a
}

/// Runs the plan on the server. `binary` goes up on ssh's input (none for a rollback).
pub fn run(t: &Target, p: &Plan, binary: Option<&Path>, dry: bool) -> Result<(), String> {
    let ssh = std::env::var("X_SSH").unwrap_or_else(|_| "ssh".into());
    let sc = script(p);
    let remote = format!("sh -c {}", quote(&sc));
    let mut args = ssh_args(t);
    let dest = args.last().cloned().unwrap_or_default();
    if dry {
        println!("x deploy --dry-run: would run `{} {} sh -c <script>`{}, the script being:", ssh, args.join(" "), binary.map(|b| format!(" with {} on its input", b.display())).unwrap_or_default());
        print!("{}", sc);
        return Ok(());
    }
    args.push(remote);
    let stdin = match binary {
        Some(b) => Stdio::from(std::fs::File::open(b).map_err(|e| format!("can't read {}: {}", b.display(), e))?),
        None => Stdio::null(),
    };
    let mut child = Command::new(&ssh)
        .args(&args)
        .stdin(stdin)
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| format!("can't run {}: {} (x deploy needs OpenSSH's ssh)", ssh, e))?;
    let mut port = None;
    if let Some(out) = child.stdout.take() {
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            match line.strip_prefix("x-deploy port=") {
                Some(n) => port = n.trim().parse::<u16>().ok(),
                None => println!("{}", line),
            }
        }
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    match status.code() {
        Some(0) => {
            let port = port.unwrap_or(8080);
            let host = if t.host.contains(':') { format!("[{}]", t.host) } else { t.host.clone() };
            println!("open http://{}:{} if the server's firewall lets that port in", host, port);
            println!("for a domain with HTTPS, put a proxy in front, for example Caddy: caddy reverse-proxy --from example.com --to localhost:{}", port);
            Ok(())
        }
        Some(255) => Err(format!("ssh couldn't sign in to {}: check that `ssh {}` works without questions (a key, and the server already known)", dest, dest)),
        _ => Err("x deploy: it failed on the server (see above)".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets() {
        let t = parse_target("ssh://deploy@example.com:2222/srv/quiz").unwrap();
        assert_eq!(t, Target { user: Some("deploy".into()), host: "example.com".into(), port: Some(2222), dir: Some("/srv/quiz".into()) });
        let t = parse_target("root@10.0.0.5").unwrap();
        assert_eq!(t, Target { user: Some("root".into()), host: "10.0.0.5".into(), port: None, dir: None });
        let t = parse_target("ssh://[2001:db8::1]:22/~/apps/quiz").unwrap();
        assert_eq!((t.host.as_str(), t.port, t.dir.as_deref()), ("2001:db8::1", Some(22), Some("~/apps/quiz")));
        assert_eq!(parse_target("ssh://example.com/").unwrap().dir, None);
        assert!(parse_target("example.com").is_err());
        assert!(parse_target("ssh://example.com:http").is_err());
        assert!(parse_target("ssh://@example.com").is_err());
        assert_eq!(safe_name("My Quiz!"), "my-quiz");
        assert_eq!(quote("it's"), "'it'\\''s'");
    }

    #[test]
    fn script_values_are_quoted() {
        let s = script(&Plan { app: "quiz".into(), dir: Some("/srv/a b'c".into()), port: Some(80), rollback: false });
        assert!(s.contains("dir='/srv/a b'\\''c'\n"));
        assert!(s.contains("port='80'\n"));
        assert!(s.contains("action=deploy\n"));
    }
}
