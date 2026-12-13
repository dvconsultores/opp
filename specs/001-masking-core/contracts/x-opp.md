# Contract: the `x-opp` map (caller-facing)

This is the public contract of OPP's masking. It changes only through a spec, and the
README is updated in the same change. Field rules: [data-model.md](../data-model.md).

## Request

The caller adds one key, `x-opp`, to the root of an OpenAI Chat Completions request body.
All example values below are synthetic.

```json
{
  "model": "deepseek-chat",
  "messages": [
    {"role": "system", "content": "You are a payroll assistant."},
    {"role": "user", "content": "Summarize this for Ana Ruiz: {{opp:data:payroll}}"}
  ],
  "x-opp": {
    "entities": [
      {"type": "EMPLOYEE", "value": "Ana Ruiz"},
      {"type": "COMPANY", "value": "Lumen Foods"}
    ],
    "data": {
      "payroll": {
        "fields": {
          "name":        {"action": "mask", "type": "EMPLOYEE"},
          "employer":    {"action": "mask", "type": "COMPANY"},
          "salary":      {"action": "keep"},
          "period":      {"action": "keep"},
          "national_id": {"action": "drop"}
        },
        "rows": [
          {"name": "Ana Ruiz", "employer": "Lumen Foods", "salary": 5200,
           "period": "2026-11", "national_id": "X-000-TEST"}
        ]
      }
    }
  }
}
```

## What the upstream receives

Numbers are random on every request; these are one possible outcome.

```json
{
  "model": "deepseek-chat",
  "messages": [
    {"role": "system", "content": "You are a payroll assistant."},
    {"role": "user", "content": "Summarize this for [EMPLOYEE_4821]: [{\"name\":\"[EMPLOYEE_4821]\",\"employer\":\"[COMPANY_907]\",\"salary\":5200,\"period\":\"2026-11\"}]"}
  ]
}
```

- `x-opp` is never sent.
- A block is rendered at its marker as a compact JSON list of records.
- Markers are expanded only in strings of the request body. Text inside data block cells
  is data: it is never scanned for markers and is rendered as is.
- A data block that no marker references is not sent.

## Actions

| Action | Effect on the field |
|--------|---------------------|
| `mask` | value replaced by a placeholder of the rule's `type` (default `VALUE`) |
| `keep` | value sent as is (declared values inside it are still masked) |
| `drop` | field removed from every row |
| none declared | masked as `VALUE`; rejected with `undeclared_field` in strict mode |

## Matching rules the caller should know

- Literal and case-insensitive. No word boundaries: a short value is also replaced inside
  longer words. Avoid values of one or two characters.
- Variants ("A. Ruiz") are separate values and get separate placeholders.
- A value masked in a block is masked everywhere in the request. Masking a number or
  true/false field therefore replaces that number or word everywhere; use `keep` or `drop`.
- A masked number or `true`/`false` is replaced by a placeholder in its cell only and is
  not matched against other text; a masked string is masked everywhere in the request.
- A declared value that occurs inside a JSON property name of the request (including
  block field names) makes the request fail with `masking_failed`.
- Content OPP cannot read as text (images, encoded files) is not masked.

## Placeholder

`[TYPE_n]`, for example `[EMPLOYEE_4821]`. Same value → same placeholder within one
request. Different on every request. Carries no information about the value.

## Response

Placeholders of this request are replaced by the real values in every string under
`choices`. Recognized forms of `[EMPLOYEE_4821]`:

| Form | Restored |
|------|----------|
| `[EMPLOYEE_4821]` | yes |
| `[employee_4821]` | yes |
| `EMPLOYEE_4821`, `employee_4821` | yes |
| `[EMPLOYEE 4821]`, `[ EMPLOYEE_4821 ]` | yes |
| `EMPLOYEE 4821` (no brackets, space) | no |
| `[EMPLOYEE_48210]`, `EMPLOYEE_4821x` | no (different token) |
| a placeholder that is not in this request's mapping | no, left untouched |

## Errors

`002-chat-completions-proxy` will return this body; the core provides its parts.

```json
{"error": {"type": "opp_error", "code": "unknown_action",
           "message": "field action must be mask, keep or drop",
           "position": "block 1, field 3"}}
```

`position` is omitted when there is none. Codes, statuses and fixed messages are listed
in data-model.md. No error ever contains a value, a field name, or message text.
