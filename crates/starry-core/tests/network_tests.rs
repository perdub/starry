use starry_core::StarryConfig;

const FLEET: &str = r#"
hosts:
  app: {address: app.example.test, ssh: {login: deploy, key: key}}
  edge: {address: edge.example.test, ssh: {login: deploy, key: key}}
services:
  app:
    web: {image: nginx:alpine, mesh_port: {port: 8000, target: 80}}
  edge:
    client: {image: alpine:3}
network:
  mesh:
    app: {address: 10.77.0.2, endpoint: "app.example.test:51820", listen_port: 51820, public_key: "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="}
    edge: {address: 10.77.0.1, endpoint: "edge.example.test:51820", listen_port: 51820, public_key: "BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBA="}
  ingress:
    edge:
      https: {web.example.test: app.web}
      tcp: {8080: app.web}
"#;

#[test]
fn renders_consistent_mesh_alias_and_ingress_backend() {
    let config = StarryConfig::from_value(&serde_yaml_ng::from_str(FLEET).unwrap()).unwrap();
    let app = config.compose_for("app").unwrap();
    assert_eq!(
        app["services"]["web"]["ports"][0].as_str(),
        Some("10.77.0.2:8000:80"),
    );
    let edge = config.compose_for("edge").unwrap();
    assert_eq!(
        edge["services"]["client"]["extra_hosts"]["web.app.starry"].as_str(),
        Some("10.77.0.2"),
    );
    assert!(
        edge["configs"]["starry-https"]["content"]
            .as_str()
            .unwrap()
            .contains("reverse_proxy 10.77.0.2:8000")
    );
    assert!(
        edge["configs"]["starry-tcp"]["content"]
            .as_str()
            .unwrap()
            .contains("server target 10.77.0.2:8000")
    );
    let wireguard = config.network.wireguard("edge").unwrap();
    assert!(wireguard.contains("AllowedIPs = 10.77.0.2/32"));
    assert!(!wireguard.contains("PrivateKey"));
}

#[test]
fn rejects_ingress_routes_to_services_without_a_mesh_port() {
    let yaml = FLEET.replace("8080: app.web", "8080: edge.client");
    let error = StarryConfig::from_value(&serde_yaml_ng::from_str(&yaml).unwrap()).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("must refer to a service with mesh_port")
    );
}
