use uuid::Uuid;

use crate::model::{RepoCommands, RepoProfile, RepoVar};

use super::templates::{
    TPL_DEEP_PR_REVIEW, TPL_FEATURE_VERIFICATION, TPL_REFACTOR_GUARD,
};

pub const REPO_ACME_API_RUST: Uuid = Uuid::from_u128(0x0000_0002_0000_4000_8000_0000_0000_0001);
pub const REPO_PULSE_WEB_APP: Uuid = Uuid::from_u128(0x0000_0002_0000_4000_8000_0000_0000_0002);
pub const REPO_INFRA_K8S_GITOPS: Uuid = Uuid::from_u128(0x0000_0002_0000_4000_8000_0000_0000_0003);

pub fn sample_repos() -> Vec<RepoProfile> {
    vec![
        RepoProfile {
            id: REPO_ACME_API_RUST,
            name: "acme-api-rust".to_string(),
            slug: "acme-api-rust".to_string(),
            local_path: None,
            remote_url: "https://github.com/org/acme-api-rust".to_string(),
            default_base_branch: "main".to_string(),
            tech_stack: vec![
                "Rust".into(),
                "Axum".into(),
                "SQLx".into(),
                "Postgres".into(),
                "Tokio".into(),
            ],
            conventions: "Use typed domain errors with thiserror; never unwrap() in request handlers; enforce idempotency keys on mutating webhook/billing routes.".to_string(),
            architecture_notes: "Hexagonal service layout: crates/api (HTTP routes & extractors), crates/domain (pure business rules), crates/store (SQLx repositories & migrations).".to_string(),
            sensitive_paths: vec![
                "crates/api/src/routes/webhooks/".into(),
                "crates/api/src/auth/".into(),
                "migrations/".into(),
            ],
            commands: RepoCommands {
                test: "cargo test --workspace".to_string(),
                lint: "cargo clippy --workspace --all-targets -- -D warnings".to_string(),
                build: "cargo build --workspace".to_string(),
                typecheck: "cargo check --workspace --all-targets".to_string(),
            },
            custom_vars: vec![
                RepoVar {
                    key: "SERVICE_PORT".to_string(),
                    value: "8080".to_string(),
                },
                RepoVar {
                    key: "DB_ENGINE".to_string(),
                    value: "PostgreSQL 16".to_string(),
                },
            ],
            default_template_id: Some(TPL_DEEP_PR_REVIEW),
            is_sample: true,
        },
        RepoProfile {
            id: REPO_PULSE_WEB_APP,
            name: "pulse-web-app".to_string(),
            slug: "pulse-web-app".to_string(),
            local_path: None,
            remote_url: "https://github.com/org/pulse-web-app".to_string(),
            default_base_branch: "main".to_string(),
            tech_stack: vec![
                "TypeScript".into(),
                "React 19".into(),
                "Next.js".into(),
                "Tailwind".into(),
                "Playwright".into(),
            ],
            conventions: "Strict TypeScript (no any); accessible keyboard focus management on dialogs; colocate Vitest specs beside components.".to_string(),
            architecture_notes: "App Router frontend with server actions in src/actions/, shared design system primitives in packages/ui/, and Playwright E2E suite in e2e/.".to_string(),
            sensitive_paths: vec![
                "src/middleware.ts".into(),
                "src/actions/auth/".into(),
                "packages/ui/src/Modal".into(),
            ],
            commands: RepoCommands {
                test: "pnpm test".to_string(),
                lint: "pnpm lint".to_string(),
                build: "pnpm build".to_string(),
                typecheck: "pnpm tsc --noEmit".to_string(),
            },
            custom_vars: vec![
                RepoVar {
                    key: "E2E_CMD".to_string(),
                    value: "pnpm playwright test".to_string(),
                },
                RepoVar {
                    key: "DESIGN_SYSTEM".to_string(),
                    value: "packages/ui".to_string(),
                },
            ],
            default_template_id: Some(TPL_FEATURE_VERIFICATION),
            is_sample: true,
        },
        RepoProfile {
            id: REPO_INFRA_K8S_GITOPS,
            name: "infra-k8s-gitops".to_string(),
            slug: "infra-k8s-gitops".to_string(),
            local_path: None,
            remote_url: "https://github.com/org/infra-k8s-gitops".to_string(),
            default_base_branch: "main".to_string(),
            tech_stack: vec![
                "Kubernetes".into(),
                "Helm".into(),
                "Kustomize".into(),
                "Terraform".into(),
                "ArgoCD".into(),
            ],
            conventions: "Every prod workload must declare resource requests/limits, PodDisruptionBudget, and non-root securityContext. Never commit unsealed secrets.".to_string(),
            architecture_notes: "clusters/staging and clusters/prod overlays compose base charts in charts/; shared Terraform modules live under terraform/modules/.".to_string(),
            sensitive_paths: vec![
                "clusters/prod/".into(),
                "terraform/modules/iam/".into(),
                "charts/ingress/".into(),
            ],
            commands: RepoCommands {
                test: "kubeconform -strict -summary clusters/".to_string(),
                lint: "helm lint charts/* && tflint --recursive".to_string(),
                build: "kustomize build clusters/prod".to_string(),
                typecheck: "terraform validate".to_string(),
            },
            custom_vars: vec![
                RepoVar {
                    key: "PROD_CLUSTER".to_string(),
                    value: "us-east-prod-01".to_string(),
                },
                RepoVar {
                    key: "GITOPS_TOOL".to_string(),
                    value: "ArgoCD".to_string(),
                },
            ],
            default_template_id: Some(TPL_REFACTOR_GUARD),
            is_sample: true,
        },
    ]
}
