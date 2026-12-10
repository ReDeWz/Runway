# Ranway Custom Extensions

Drop any folder containing an `extension.json` manifest here (or click **New Custom Extension** inside Ranway's **Extensions** tab).

## Manifest Schema (`<extension-id>/extension.json`)

```json
{
  "id": "git-status-audit",
  "name": "Git Status Audit",
  "version": "1.0.0",
  "author": "Custom",
  "category": "Tools",
  "description": "Quick Git working tree summary inside the selected project.",
  "kind": "custom",
  "enabled": true,
  "capabilities": ["custom-command"],
  "actions": [
    {
      "id": "run",
      "label": "Run Git Status",
      "command": "git status -sb",
      "description": "Show concise Git status in Live Console"
    }
  ]
}
```

Enabled custom extensions automatically appear in the selected project's **Inspector -> Services -> Extension Actions** panel and stream output into Ranway's Live Console.
