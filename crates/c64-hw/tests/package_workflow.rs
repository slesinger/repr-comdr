// The Package workflow publishes only the Linux, Windows and macOS archives as a
// GitHub release; the web archive stays in the run artifacts (issue #131).

const WORKFLOW: &str = include_str!("../../../.github/workflows/package.yml");

#[test]
fn release_publishes_no_web_package() {
    let (_, release) = WORKFLOW
        .split_once("\n  release:\n")
        .expect("package.yml has a release job");
    let (_, publish) = release
        .split_once("      - name: Publish\n")
        .expect("release job has a Publish step");

    let removal = publish
        .find("rm -f -- *\"-web.\"*")
        .expect("Publish step removes the web archive from dist");
    for step in [
        "ls -l",
        "sha256sum",
        "gh release upload",
        "gh release create",
    ] {
        let pos = publish
            .find(step)
            .unwrap_or_else(|| panic!("Publish step runs `{step}`"));
        assert!(
            removal < pos,
            "the web archive must be removed before `{step}` runs"
        );
    }

    let package_check = publish
        .lines()
        .find(|line| line.trim_start().starts_with("for t in "))
        .expect("Publish step checks the packages");
    assert!(
        !package_check.split_whitespace().any(|t| t == "web"),
        "the package check must not expect a web package: {package_check}"
    );
}
