//! Gives the program its icon and its name, and asks for the current style of Windows' own dialogs.
fn main() {
    println!("cargo:rerun-if-changed=taskbar.ico");
    #[cfg(windows)]
    tauri_winres::WindowsResource::new()
        .set_icon("taskbar.ico")
        .set("ProductName", "Drift Taskbar")
        .set("FileDescription", "Drift Taskbar")
        .set_manifest(
            r#"<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <dependency><dependentAssembly>
    <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
  </dependentAssembly></dependency>
</assembly>"#,
        )
        .compile_for_everything() // the tests need the dialogs too
        .expect("the icon and name could not be added");
}
