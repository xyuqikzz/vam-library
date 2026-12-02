use std::path::{Path, PathBuf};

/// Decompose a filename without inventing an alias for a renamed package.
/// Only a complete, in-range decimal version can be used for version ordering.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct PackageIdentity<'a> {
    pub id: &'a str,
    pub creator: &'a str,
    pub name: &'a str,
    pub version: Option<i32>,
}

/// 剥离 `.var` 或 `.var.disabled` 后缀，返回 `(包干名, 是否启用)`。
pub(crate) fn strip_var_suffix(filename: &str) -> Option<(&str, bool)> {
    const DISABLED_LEN: usize = ".var.disabled".len();
    const VAR_LEN: usize = ".var".len();
    if filename.len() > DISABLED_LEN
        && filename.is_char_boundary(filename.len() - DISABLED_LEN)
        && filename[filename.len() - DISABLED_LEN..].eq_ignore_ascii_case(".var.disabled")
    {
        return Some((&filename[..filename.len() - DISABLED_LEN], false));
    }
    if filename.len() > VAR_LEN
        && filename.is_char_boundary(filename.len() - VAR_LEN)
        && filename[filename.len() - VAR_LEN..].eq_ignore_ascii_case(".var")
    {
        return Some((&filename[..filename.len() - VAR_LEN], true));
    }
    None
}

/// 判断路径是否为受支持的 VaM 资源包文件（`.var` 或 `.var.disabled`，大小写不敏感）。
pub(crate) fn is_var_package_path(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .and_then(strip_var_suffix)
        .is_some()
}

/// 判断路径是否处于 `.var.disabled` 禁用状态。
pub(crate) fn is_disabled_var_path(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .and_then(strip_var_suffix)
        .is_some_and(|(_, enabled)| !enabled)
}

/// 提取 `.var` 或 `.var.disabled` 文件的包干名（不含 `.var` / `.var.disabled` 后缀）。
pub(crate) fn package_stem(path: &Path) -> Option<&str> {
    path.file_name()
        .and_then(|name| name.to_str())
        .and_then(strip_var_suffix)
        .map(|(stem, _)| stem)
}

/// 计算 `.var` 与 `.var.disabled` 互相切换后的目标路径；非资源包路径返回 None。
pub(crate) fn toggled_var_path(path: &Path, enable: bool) -> Option<PathBuf> {
    let filename = path.file_name()?.to_str()?;
    let (_, currently_enabled) = strip_var_suffix(filename)?;
    if currently_enabled == enable {
        return Some(path.to_path_buf());
    }
    let next_name = if enable {
        // 去掉末尾 9 字节 `.disabled`
        let disabled_suffix_len = ".disabled".len();
        filename[..filename.len() - disabled_suffix_len].to_string()
    } else {
        format!("{filename}.disabled")
    };
    Some(path.with_file_name(next_name))
}

pub(crate) fn from_path(path: &Path) -> Option<PackageIdentity<'_>> {
    from_id(package_stem(path)?)
}

pub(crate) fn from_id(id: &str) -> Option<PackageIdentity<'_>> {
    if id.chars().any(|c| c.is_control() || "<>:\"/\\|?*".contains(c))
        || id.split('.').any(|part| part.trim().is_empty() || part.trim() != part)
    {
        return None;
    }
    // The first separator identifies the author; only the last identifies a
    // version. Dots in the package name and the original ID remain untouched.
    let (creator, remainder) = id.split_once('.')?;
    let (name, version) = match remainder.rsplit_once('.') {
        Some((name, text)) => {
            let version = text.bytes().all(|c| c.is_ascii_digit())
                .then(|| text.parse::<i32>().ok()).flatten();
            (name, version)
        }
        None => (remainder, None),
    };
    Some(PackageIdentity { id, creator, name, version })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decomposes_names_without_guessing_versions_or_changing_ids() {
        for (filename, creator, name, version) in [
            ("Author.Sub.Name.12.VAR", "Author", "Sub.Name", Some(12)),
            ("Author.Name.001.var", "Author", "Name", Some(1)),
            ("作者.长发.0.var", "作者", "长发", Some(0)),
            ("Qing.Alet01.1_2.var", "Qing", "Alet01", None),
            ("Author.Name.1 (2).var", "Author", "Name", None),
            ("Author.Name.v3.var", "Author", "Name", None),
            ("V2.Morphs.latest.var", "V2", "Morphs", None),
            ("Author.Name.var", "Author", "Name", None),
            ("Author.Name.2147483648.var", "Author", "Name", None),
            ("Author.Name.-1.var", "Author", "Name", None),
        ] {
            let parsed = from_path(Path::new(filename)).unwrap();
            assert_eq!(parsed.id, &filename[..filename.len() - 4]);
            assert_eq!((parsed.creator, parsed.name, parsed.version), (creator, name, version));
        }
    }

    #[test]
    fn ambiguous_or_unsafe_names_are_not_silently_repaired() {
        for filename in ["BadName.var", ".Name.1.var", "Author..1.var",
            "Author.Name..var", "Author. .1.var", " Author.Name.1.var",
            "Author.Name.1 .var", "Author.Na:me.1.var", "Author.Name.1.zip"] {
            assert!(from_path(Path::new(filename)).is_none(), "{filename}");
        }
    }

    #[test]
    fn disabled_var_suffix_parses_same_identity_and_toggles_cleanly() {
        let disabled = Path::new("E:/VaM/AddonPackages/Author.Sub.Scene.12.var.disabled");
        assert!(is_var_package_path(disabled));
        assert!(is_disabled_var_path(disabled));
        assert_eq!(package_stem(disabled), Some("Author.Sub.Scene.12"));
        let id = from_path(disabled).unwrap();
        assert_eq!((id.id, id.creator, id.name, id.version), ("Author.Sub.Scene.12", "Author", "Sub.Scene", Some(12)));

        let enabled = toggled_var_path(disabled, true).unwrap();
        assert_eq!(enabled, Path::new("E:/VaM/AddonPackages/Author.Sub.Scene.12.var"));
        assert!(!is_disabled_var_path(&enabled));
        assert_eq!(toggled_var_path(&enabled, false).unwrap(), disabled);
        assert_eq!(toggled_var_path(disabled, false).unwrap(), disabled);
        assert_eq!(toggled_var_path(&enabled, true).unwrap(), enabled);
    }
}
