use crate::{Failure, Res, args::PluginCmd, print_json};
use mico_config::{Paths, plugins};
pub fn run(paths: &Paths, action: PluginCmd, json: bool) -> Res<()> {
    let root = &paths.plugins_dir;
    let error = |e: std::io::Error| Failure::Usage(e.to_string());
    let path = match action {
        PluginCmd::Dir => root.clone(),
        PluginCmd::List => {
            let files = plugins::artifacts(root).map_err(error)?;
            if json {
                print_json(&files)
            } else {
                for f in files {
                    println!("{}", f.display());
                }
            }
            return Ok(());
        }
        PluginCmd::Install { plugin } => plugins::install(root, &plugin).map_err(error)?,
        PluginCmd::Remove { name } => {
            plugins::remove(root, &name).map_err(error)?;
            root.join(name)
        }
    };
    if json {
        print_json(&path)
    } else {
        println!("{}", path.display());
    }
    Ok(())
}
