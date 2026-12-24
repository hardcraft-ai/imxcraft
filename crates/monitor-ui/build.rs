// SPDX-License-Identifier: Apache-2.0
fn main() {
    let c = slint_build::CompilerConfiguration::new()
        .embed_resources(slint_build::EmbedResourcesKind::EmbedForSoftwareRenderer);
    slint_build::compile_with_config("ui/monitor.slint", c).unwrap();
}
