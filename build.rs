//! Собирает значок Xenon Helper.ico из того же рисунка, что и в окне, и встраивает его в .exe.

#[allow(dead_code)]
mod logo {
    include!("src/logo_raster.rs");
}

use std::io::Write;

fn ico(sizes: &[usize]) -> Vec<u8> {
    let images: Vec<Vec<u8>> = sizes
        .iter()
        .map(|&n| {
            let rgba = logo::render_logo(n);
            let mut b = Vec::new();
            // BITMAPINFOHEADER: высота удвоена (цвет + маска).
            b.extend_from_slice(&40u32.to_le_bytes());
            b.extend_from_slice(&(n as i32).to_le_bytes());
            b.extend_from_slice(&((n * 2) as i32).to_le_bytes());
            b.extend_from_slice(&1u16.to_le_bytes());
            b.extend_from_slice(&32u16.to_le_bytes());
            b.extend_from_slice(&[0u8; 24]);
            for y in (0..n).rev() {
                for x in 0..n {
                    let i = (y * n + x) * 4;
                    b.extend_from_slice(&[rgba[i + 2], rgba[i + 1], rgba[i], rgba[i + 3]]);
                }
            }
            let mask_row = (n.div_ceil(32)) * 4;
            b.extend(std::iter::repeat_n(0u8, mask_row * n));
            b
        })
        .collect();
    let mut out = Vec::new();
    out.extend_from_slice(&[0, 0, 1, 0]);
    out.extend_from_slice(&(sizes.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * sizes.len();
    for (n, img) in sizes.iter().zip(&images) {
        let d = if *n >= 256 { 0 } else { *n as u8 };
        out.extend_from_slice(&[d, d, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&(img.len() as u32).to_le_bytes());
        out.extend_from_slice(&(offset as u32).to_le_bytes());
        offset += img.len();
    }
    for img in images {
        out.extend_from_slice(&img);
    }
    out
}

fn main() {
    println!("cargo:rerun-if-changed=src/logo_raster.rs");
    println!("cargo:rerun-if-changed=build.rs");
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let ico_path = out.join("xenon.ico");
    std::fs::write(&ico_path, ico(&[16, 20, 24, 32, 40, 48, 64, 128, 256])).unwrap();
    let rc_path = out.join("xenon.rc");
    let mut rc = std::fs::File::create(&rc_path).unwrap();
    writeln!(rc, "1 ICON \"{}\"", ico_path.display().to_string().replace('\\', "\\\\")).unwrap();
    // Манифест: обычный запуск без прав администратора (их программа просит отдельно для
    // конкретного действия), поддержка Windows 10/11 и чёткий интерфейс на мониторах с масштабом.
    let manifest_path = out.join("xenon.manifest");
    std::fs::write(&manifest_path, MANIFEST).unwrap();
    writeln!(rc, "1 24 \"{}\"", manifest_path.display().to_string().replace('\\', "\\\\")).unwrap();
    // Сведения о версии: так программа подписана в Проводнике, Диспетчере задач и запросе UAC.
    let v = std::env::var("CARGO_PKG_VERSION").unwrap();
    writeln!(
        rc,
        r#"1 VERSIONINFO
FILEVERSION {n},0
PRODUCTVERSION {n},0
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "CompanyName", "Xenon Helper"
      VALUE "ProductName", "Xenon Helper"
      VALUE "InternalName", "XenonHelper"
      VALUE "LegalCopyright", "Xenon Helper"
      VALUE "Comments", "Windows setup helper after reinstall"
      VALUE "FileDescription", "Xenon Helper - Windows setup"
      VALUE "OriginalFilename", "Xenon Helper.exe"
      VALUE "ProductVersion", "{v}"
      VALUE "FileVersion", "{v}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x0409, 0x04B0
  END
END"#,
        n = v.replace('.', ",")
    )
    .unwrap();
    drop(rc);
    let _ = embed_resource::compile(&rc_path, embed_resource::NONE);
}

const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity type="win32" name="XenonHelper" version="1.0.0.0"/>
  <description>Xenon Helper</description>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
    </application>
  </compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
      <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
    </windowsSettings>
  </application>
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
</assembly>
"#;
