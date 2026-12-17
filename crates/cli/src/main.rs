use std::path::Path;

use core::desktop::applications_in_dir;

fn main() {
    let dir = Path::new("/usr/share/applications");
    let apps = applications_in_dir(dir);
    
    for app in apps {
        println!("{}", app.name.as_deref().unwrap_or("Unnamed"));
    }
}
