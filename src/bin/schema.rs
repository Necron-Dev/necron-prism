fn main() -> anyhow::Result<()> {
    let schema = schemars::schema_for!(necron_prism::config::NecronPrismConfig);
    std::fs::write(
        "config.schema.json",
        serde_json::to_string_pretty(&schema)? + "\n",
    )?;
    println!("config.schema.json generated");
    Ok(())
}
