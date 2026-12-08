mod dashboard;
mod express;
mod ip;
pub(crate) mod outline;
mod waybar;

pub fn main(args: &[String]) -> crate::common::Result<()> {
    if matches!(args, [action] if action == "waybar") {
        waybar::run()
    } else {
        express::main(args)
    }
}
