//! Launch options from the command line and the environment.

use super::*;

/// A frame drawn without a window.
pub(super) struct Still {
    pub(super) file: PathBuf,
    pub(super) ticks: u32,
    pub(super) size: [i32; 2],
}

/// Pending CLI co-op action applied once startup completes.
#[derive(Debug, Clone, Default)]
pub(super) struct CoopCliConfig {
    pub(super) host: bool,
    pub(super) join: Option<String>,
    pub(super) player_name: Option<String>,
    pub(super) loopback: bool,
}

/// Parsed CLI launch configuration.
pub(super) struct LaunchConfig {
    pub(super) install: PathBuf,
    /// `Some(pack_dir)` when launching in zero-commercial-asset standalone
    /// `open-pack/` mode (via `--open-pack [dir]` or automatic fallback when
    /// neither `<install>` nor `SIMS_INSTALL` is provided).
    pub(super) open_pack: Option<PathBuf>,
    /// `Some(house)` for direct house launch or `--png`; `None` for the
    /// Neighborhood screen shell.
    pub(super) house: Option<PathBuf>,
    pub(super) answers: Vec<u8>,
    pub(super) play: bool,
    pub(super) debug: bool,
    pub(super) still: Option<Still>,
    pub(super) mute: bool,
    pub(super) saves: PathBuf,
    pub(super) coop: CoopCliConfig,
}

pub(super) fn parse_launch_args<I>(
    args: I,
    env_install: Option<PathBuf>,
) -> Result<LaunchConfig, String>
where
    I: IntoIterator<Item = std::ffi::OsString>,
{
    let usage = "usage: sims-game [--open-pack [<dir>]] [<install>] [<house file>] [--neighborhood] \
                 [--answers A,B,...] [--mute] [--play | --strict] [--debug] [--saves <file>] \
                 [--host | --join <ticket>] [--player-name <name>] [--coop-loopback] \
                 [--png <file> [--ticks N] [--size WxH]]";
    let mut paths = Vec::new();
    let mut answers = None;
    let mut png = None;
    let mut ticks = 0;
    let mut size = [800, 600];
    let mut mute = false;
    let mut play_flag = false;
    let mut strict_flag = false;
    let mut debug = false;
    let mut neighborhood_flag = false;
    let mut open_pack_flag = false;
    let mut open_pack_explicit: Option<PathBuf> = None;
    let mut saves = PathBuf::from("sims-game-saves.redb");
    let mut coop = CoopCliConfig::default();
    let mut args = args.into_iter().peekable();
    while let Some(arg) = args.next() {
        let mut text = |name: &str| -> Result<String, String> {
            args.next()
                .and_then(|a| a.into_string().ok())
                .ok_or_else(|| format!("{name} needs a value"))
        };
        if arg == "--mute" {
            mute = true;
        } else if arg == "--play" {
            play_flag = true;
        } else if arg == "--strict" {
            strict_flag = true;
        } else if arg == "--debug" {
            debug = true;
        } else if arg == "--neighborhood" {
            neighborhood_flag = true;
        } else if arg == "--open-pack" {
            open_pack_flag = true;
            if let Some(next) = args.peek()
                && !next.to_str().is_some_and(|s| s.starts_with("--"))
            {
                open_pack_explicit = Some(PathBuf::from(args.next().expect("peeked")));
            }
        } else if let Some(val) = arg.to_str().and_then(|s| s.strip_prefix("--open-pack=")) {
            if val.trim().is_empty() {
                return Err("--open-pack= needs a directory path".into());
            }
            open_pack_flag = true;
            open_pack_explicit = Some(PathBuf::from(val));
        } else if arg == "--host" {
            coop.host = true;
        } else if arg == "--join" {
            let ticket = text("--join")?;
            let trimmed = ticket.trim().to_owned();
            sims_net::InviteTicket::decode_string(&trimmed)
                .map_err(|e| format!("--join invalid invite ticket: {e}"))?;
            coop.join = Some(trimmed);
        } else if arg == "--player-name" {
            let name = text("--player-name")?;
            let trimmed = name.trim();
            if trimmed.is_empty() {
                return Err("--player-name cannot be empty".into());
            }
            coop.player_name = Some(trimmed.to_owned());
        } else if arg == "--coop-loopback" {
            coop.loopback = true;
        } else if arg == "--saves" {
            saves = PathBuf::from(text("--saves")?);
        } else if arg == "--png" {
            png = Some(PathBuf::from(text("--png")?));
        } else if arg == "--ticks" {
            let n = text("--ticks")?;
            ticks = n.parse().map_err(|e| format!("--ticks {n}: {e}"))?;
        } else if arg == "--size" {
            let n = text("--size")?;
            let parsed = n
                .split_once('x')
                .and_then(|(w, h)| Some([w.parse().ok()?, h.parse().ok()?]))
                .filter(|s: &[i32; 2]| s.iter().all(|&v| (1..=8192).contains(&v)));
            size = parsed.ok_or_else(|| format!("--size {n}: give WIDTHxHEIGHT"))?;
        } else if arg == "--answers" {
            let list = args.next().ok_or(usage)?;
            let list = list.to_str().ok_or("--answers must be Unicode")?;
            answers = Some(
                list.split(',')
                    .filter(|s| !s.is_empty())
                    .map(str::parse)
                    .collect::<Result<Vec<u8>, _>>()
                    .map_err(|e| format!("--answers {list}: {e}"))?,
            );
        } else if arg.to_str().is_some_and(|a| a.starts_with("--")) {
            return Err(usage.into());
        } else {
            paths.push(PathBuf::from(arg));
        }
    }
    if play_flag && strict_flag {
        return Err("--play and --strict cannot be combined".into());
    }
    if coop.host && coop.join.is_some() {
        return Err("--host and --join cannot be combined".into());
    }
    if png.is_some() && (coop.host || coop.join.is_some()) {
        return Err("--png cannot be combined with --host or --join".into());
    }
    // Interactive desktop play defaults to graceful play mode (`play: true`)
    // unless `--strict` is explicitly requested; headless `--png` captures keep
    // strict mode by default unless `--play` is explicitly given.
    let play = if strict_flag {
        false
    } else if play_flag {
        true
    } else {
        png.is_none()
    };

    if open_pack_flag {
        if !paths.is_empty() {
            return Err("--open-pack cannot be combined with an install or house path".into());
        }
        if neighborhood_flag {
            return Err("--open-pack cannot be combined with --neighborhood".into());
        }
        if coop.host || coop.join.is_some() {
            return Err("--open-pack cannot be combined with --host or --join".into());
        }
        let pack_dir = match open_pack_explicit {
            Some(dir) => dir,
            None => sims_game::open_pack::discover_open_pack_dir().ok_or_else(|| {
                "could not locate standalone open-pack/ directory (pass --open-pack <dir>)"
                    .to_owned()
            })?,
        };
        let still = png.map(|file| Still { file, ticks, size });
        return Ok(LaunchConfig {
            install: pack_dir.clone(),
            open_pack: Some(pack_dir),
            house: None,
            answers: answers.unwrap_or_default(),
            play,
            debug,
            still,
            mute,
            saves,
            coop,
        });
    }

    let mut paths = paths.into_iter();
    let install = match paths.next() {
        Some(path) => path,
        None => match env_install {
            Some(env_path) => env_path,
            None => {
                // Automatic zero-commercial-asset standalone fallback when neither
                // `<install>` nor `SIMS_INSTALL` is provided.
                if neighborhood_flag {
                    return Err(
                        "--neighborhood requires a Complete Collection install or SIMS_INSTALL"
                            .into(),
                    );
                }
                if coop.host || coop.join.is_some() {
                    return Err(
                        "--host/--join requires a Complete Collection install or SIMS_INSTALL"
                            .into(),
                    );
                }
                let pack_dir = sims_game::open_pack::discover_open_pack_dir().ok_or_else(|| {
                    "give the install, set SIMS_INSTALL, or run with --open-pack <dir>".to_owned()
                })?;
                let still = png.map(|file| Still { file, ticks, size });
                return Ok(LaunchConfig {
                    install: pack_dir.clone(),
                    open_pack: Some(pack_dir),
                    house: None,
                    answers: answers.unwrap_or_default(),
                    play,
                    debug,
                    still,
                    mute,
                    saves,
                    coop,
                });
            }
        },
    };
    let explicit_house = paths.next();
    if paths.next().is_some() {
        return Err(usage.into());
    }
    let goths = goth_house(&install);
    let house = if neighborhood_flag && png.is_none() {
        if explicit_house.is_some() {
            return Err("--neighborhood cannot be combined with a house file".into());
        }
        None
    } else if png.is_some() {
        Some(explicit_house.unwrap_or_else(|| goths.clone()))
    } else {
        explicit_house
    };
    // In the window the player answers; a still has nobody to.
    let answers = answers.unwrap_or_else(|| {
        if house.as_ref() == Some(&goths) && png.is_some() {
            vec![3]
        } else {
            Vec::new()
        }
    });
    let still = png.map(|file| Still { file, ticks, size });
    Ok(LaunchConfig {
        install,
        open_pack: None,
        house,
        answers,
        play,
        debug,
        still,
        mute,
        saves,
        coop,
    })
}

pub(super) fn options() -> Result<LaunchConfig, String> {
    parse_launch_args(
        std::env::args_os().skip(1),
        std::env::var_os("SIMS_INSTALL").map(PathBuf::from),
    )
}
