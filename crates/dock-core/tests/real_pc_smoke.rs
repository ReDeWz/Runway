use dock_core::detector::inspect_project_folder;
use dock_core::inspector::FsProjectInspector;
use dock_core::models::ProjectCategory;
use dock_core::ports::ProjectInspectorPort;
use std::fs;
use tempfile::tempdir;

#[test]
fn detects_polyglot_monorepo_and_fullstack_layouts() {
    let tmp = tempdir().unwrap();

    // 1. Full-Stack Java Spring Boot + Vite project (<Name>_Backend + <Name>_Frontend)
    let fullstack = tmp.path().join("sample-fullstack");
    fs::create_dir_all(fullstack.join("App_Backend/src/main/java/com/acme")).unwrap();
    fs::create_dir_all(fullstack.join("App_Frontend/src")).unwrap();
    fs::write(
        fullstack.join("App_Backend/pom.xml"),
        "<project><dependencies><dependency><artifactId>spring-boot-starter-web</artifactId></dependency></dependencies></project>",
    )
    .unwrap();
    fs::write(
        fullstack.join("App_Backend/src/main/java/com/acme/UserController.java"),
        r#"
package com.acme;
public record CreateUserRequest(String email, String username, int age) {}
@RestController
@RequestMapping("/api/v1/users")
public class UserController {
    @PostMapping
    public void create(@RequestBody CreateUserRequest req) {}
    @GetMapping("/{id}")
    public void get(@PathVariable String id) {}
}
"#,
    )
    .unwrap();
    fs::write(
        fullstack.join("App_Frontend/package.json"),
        r#"{"name":"app-frontend","scripts":{"dev":"vite"},"dependencies":{"react":"^19.0.0","vite":"^6.0.0"}}"#,
    )
    .unwrap();
    fs::write(fullstack.join("App_Frontend/src/main.tsx"), "export const app = 'ready';\n").unwrap();

    let p = inspect_project_folder(&fullstack).unwrap();
    assert_eq!(p.category, ProjectCategory::Fullstack);
    assert!(p.services.len() >= 2, "expected backend + frontend services, got {:?}", p.services);

    // 2. Polyglot Monorepo (apps/web Next.js + apps/core-api Gradle + docker-compose)
    let mono = tmp.path().join("acme-monorepo");
    fs::create_dir_all(mono.join("apps/web/src/app/api/health")).unwrap();
    fs::create_dir_all(mono.join("apps/core-api/src/main/java/com/acme")).unwrap();
    fs::write(mono.join("pnpm-workspace.yaml"), "packages:\n  - 'apps/*'\n").unwrap();
    fs::write(
        mono.join("docker-compose.yml"),
        "services:\n  postgres:\n    image: postgres:16-alpine\n    ports:\n      - '5432:5432'\n  valkey:\n    image: valkey/valkey:8-alpine\n    ports:\n      - '6379:6379'\n",
    )
    .unwrap();
    fs::write(
        mono.join("apps/web/package.json"),
        r#"{"name":"web","scripts":{"dev":"next dev"},"dependencies":{"next":"15.0.0","react":"19.0.0"}}"#,
    )
    .unwrap();
    fs::write(
        mono.join("apps/web/src/app/api/health/route.ts"),
        "export async function GET() { return Response.json({ ok: true }); }\n",
    )
    .unwrap();
    fs::write(mono.join("apps/core-api/build.gradle.kts"), "plugins { java }\n").unwrap();
    fs::write(
        mono.join("apps/core-api/src/main/java/com/acme/SessionController.java"),
        r#"
public record CreateSessionRequest(String email, String password) {}
@RestController
@RequestMapping("/v1/auth")
public class SessionController {
    @PostMapping("/sessions")
    public void login(@RequestBody CreateSessionRequest body) {}
}
"#,
    )
    .unwrap();

    let mp = inspect_project_folder(&mono).unwrap();
    assert_eq!(mp.category, ProjectCategory::Monorepo);
    assert!(mp.services.len() >= 2, "expected monorepo services");
    assert!(mp.databases.len() >= 2, "expected postgres + valkey bindings");
}

#[test]
fn deep_inspects_synthetic_monorepo_with_3d_rest_api_and_grep() {
    let tmp = tempdir().unwrap();
    let root = tmp.path().join("demo-suite");
    fs::create_dir_all(root.join("apps/api/src/main/java/com/demo")).unwrap();
    fs::create_dir_all(root.join("apps/web/src/app/api/items")).unwrap();
    fs::write(root.join("pnpm-workspace.yaml"), "packages:\n  - 'apps/*'\n").unwrap();
    fs::write(root.join("apps/api/pom.xml"), "<project><artifactId>api</artifactId></project>").unwrap();
    fs::write(
        root.join("apps/api/src/main/java/com/demo/ItemsController.java"),
        r#"
public record CreateItemDto(String title, String description, int quantity) {}
@RestController
@RequestMapping("/api/items")
public class ItemsController {
    @PostMapping
    public void create(@RequestBody CreateItemDto dto) {}
    @GetMapping("/{id}")
    public void get(@PathVariable String id) {}
}
"#,
    )
    .unwrap();
    fs::write(
        root.join("apps/web/package.json"),
        r#"{"name":"web","scripts":{"dev":"next dev"},"dependencies":{"next":"15.0.0","react":"19.0.0"}}"#,
    )
    .unwrap();
    fs::write(
        root.join("apps/web/src/app/api/items/route.ts"),
        "export async function GET() { return Response.json([]); }\n",
    )
    .unwrap();

    let project = inspect_project_folder(&root).unwrap();
    let inspector = FsProjectInspector::new();
    let report = inspector.inspect_project(&project, false).unwrap();

    assert!(report.source_files >= 4);
    assert!(report.nodes_3d.len() >= 2);
    assert!(report.api_endpoints.len() >= 3);

    let post_ep = report
        .api_endpoints
        .iter()
        .find(|e| e.method == "POST" && e.sample_body.is_some())
        .expect("expected POST endpoint with literal + empty DTO payload");
    assert!(post_ep.sample_body.as_deref().unwrap_or("").contains("title"));
    assert!(post_ep.empty_body.as_deref().unwrap_or("").contains("quantity"));

    let hits = inspector.search_project_content(&project, "CreateItemDto", 10).unwrap();
    assert!(!hits.is_empty());
    let file_view = inspector.read_project_file(&project, &hits[0].rel_path).unwrap();
    assert!(file_view.content.contains("CreateItemDto"));
}
