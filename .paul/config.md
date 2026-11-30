# Project Config

**Project:** vtradingview
**Created:** 2026-11-23

## Mode

```yaml
mode: lite   # lite (default) | standard | full; see paul-config "Mode"
```

## Project Settings

```yaml
project:
  name: vtradingview
  version: 0.2.0
```

## Tools

```yaml
tools:
  container: kiri       # default; docker is the fallback
  browser: obscura      # default; playwright is the fallback
```

## Integrations

### SonarQube

```yaml
sonarqube:
  enabled: false
```

### Enterprise Plan Audit

```yaml
enterprise_plan_audit:
  enabled: false
```

### Security Audit

```yaml
security_audit:
  enabled: false
  default_profile: standard
```

## Special Flows

```yaml
special_flows:
  pstack: disabled
  pstack_stage: plan
  uxui: enabled            # lite customization: design track D3 done for a rendered surface
  design_research: disabled # the spec does not yet specify motion (C17 open)
  row_overrides: {}
  disabled_rows: []
```

## Preferences

```yaml
preferences:
  auto_commit: false
  verbose_output: false
  debt_store: true
  learnings: false
  parallel_agents: true
  reflect: none
  judge_rounds: 0
  unattended: false
  session_reset: plan
```

---
*Config created: 2026-11-23 by /seed launch (lite defaults; uxui on). Updated 2026-11-23 via /paul-config: mode full. Updated 2026-11-24 via /paul-config: preferences.session_reset = plan (full, customized). Updated 2026-11-29 via /paul-config: mode lite (pstack, reflect pstack, learnings, Security Audit off; session_reset kept plan).*
