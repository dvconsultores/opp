# Feature Specification: Masking Core

**Feature Branch**: `001-masking-core`

**Created**: 2026-12-06

**Status**: Draft

**Input**: User description: "001-masking-core: map format, mask/keep/drop, placeholder generation, restore." (taken from the constitution's planned first spec; confirmed by the user. Structured data blocks live inside `x-opp` and are rendered at a reference marker; confirmed by the user.)

## Scope

This spec defines the masking core of OPP: what the caller declares (the `x-opp` map), how
a chat request is turned into a masked request, how placeholders are generated, and how a
complete (non-streaming) response is restored.

Out of scope here, covered by later specs: the network endpoint, upstream forwarding and
size limits (`002-chat-completions-proxy`), restoring streamed responses
(`003-streaming-restore`), and packaging and README (`004-docker-and-readme`).

"Caller" means the backend application that sends chat requests through OPP.
"Upstream" means the AI API that receives the masked request.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Declared values are replaced everywhere (Priority: P1)

A caller sends a chat request together with a list of sensitive values, each with a type
label it chose (for example `EMPLOYEE`, `COMPANY`). OPP produces a masked request in which
every occurrence of every declared value, in every message of every role and in tool-call
arguments, is replaced by a typed placeholder such as `[EMPLOYEE_3]`.

**Why this priority**: This is the reason OPP exists (constitution Principle I). Without
it nothing else has value.

**Independent Test**: Give the core a multi-turn request and a list of declared values;
search the complete masked output for each declared value and find none.

**Acceptance Scenarios**:

1. **Given** a request with system, user, assistant and tool messages that all mention
   "Ana Ruiz", and "Ana Ruiz" declared as `EMPLOYEE`, **When** the request is masked,
   **Then** every mention is replaced by the same `[EMPLOYEE_n]` placeholder and
   "Ana Ruiz" appears nowhere in the masked request.
2. **Given** an assistant message whose tool-call arguments contain a declared value,
   **When** the request is masked, **Then** the value is replaced inside the arguments and
   the arguments are still well-formed.
3. **Given** "Ana Ruiz" and "Ana Ruiz Consulting" both declared, **When** a message
   mentions "Ana Ruiz Consulting", **Then** the longer value is replaced as a whole and no
   fragment of either declared value is left behind.
4. **Given** a declared value written in the message with different letter case
   ("ANA RUIZ"), **When** the request is masked, **Then** it is still replaced.
5. **Given** a request with no `x-opp` object, **When** it is processed, **Then** the
   request is unchanged.
6. **Given** any request with an `x-opp` object, **When** it is masked, **Then** the
   masked request contains no `x-opp` object.

---

### User Story 2 - Real values come back in the response (Priority: P1)

The upstream answers using placeholders. Before the response reaches the caller, OPP puts
the real values back, in message text and in tool-call arguments, so the caller and its
end users never see a placeholder that OPP created.

**Why this priority**: A masked request with an unrestored answer is unusable for a chat
product. Mask and restore together form the smallest useful product.

**Independent Test**: Mask a request, hand the core a response that uses the generated
placeholders (including altered forms), and check that the restored response contains the
original values and none of the generated placeholders.

**Acceptance Scenarios**:

1. **Given** a response containing `[EMPLOYEE_3]` and a request mapping where that
   placeholder stands for "Ana Ruiz", **When** the response is restored, **Then** the
   caller receives "Ana Ruiz" in its place.
2. **Given** a response where the model altered the placeholder to `[employee_3]`,
   `EMPLOYEE_3`, `[EMPLOYEE 3]` or `[ EMPLOYEE_3 ]`, **When** the response is restored,
   **Then** each form is replaced by the real value.
3. **Given** a response containing `[EMPLOYEE_31]` when only `[EMPLOYEE_3]` is in the
   mapping, **When** the response is restored, **Then** `[EMPLOYEE_31]` is left untouched.
4. **Given** a response whose tool-call arguments contain a placeholder for a value that
   includes quotation marks or line breaks, **When** the response is restored, **Then**
   the arguments contain the real value and are still well-formed.
5. **Given** a response with several answer choices, **When** it is restored, **Then**
   placeholders are restored in every choice.

---

### User Story 3 - Field-by-field control over structured data (Priority: P2)

A caller wants the model to reason over a table of records (for example payroll rows).
It places the rows in a named data block inside `x-opp`, declares for each field whether
it is masked, kept or dropped, and writes a reference marker in a message where the table
should appear. OPP renders the block at the marker with names masked, numbers visible and
dropped fields absent.

**Why this priority**: Structured data is where most identifying text lives in business
chat products, and the default-deny rule (Principle III) applies to it. Free-text masking
(Story 1) is usable without it, so it comes second.

**Independent Test**: Submit a data block with one field per action plus one undeclared
field; verify the rendered block in the masked request field by field, in default mode and
in strict mode.

**Acceptance Scenarios**:

1. **Given** a block with `name` → mask as `EMPLOYEE`, `salary` → keep, `national_id` →
   drop, **When** the request is masked, **Then** the rendered rows show a placeholder for
   `name`, the original `salary`, and no `national_id` field at all.
2. **Given** a row with a field that has no declared action, in default mode, **When**
   the request is masked, **Then** that field's value is masked.
3. **Given** the same row in strict mode, **When** the request is processed, **Then** the
   request is rejected and nothing is produced for the upstream.
4. **Given** a name that appears in a masked field and also in a user message, **When**
   the request is masked, **Then** both places show the same placeholder.
5. **Given** a field rule with an action other than `mask`, `keep` or `drop`, **When**
   the request is processed, **Then** it is rejected as invalid.
6. **Given** a message that references a block name not present in `x-opp`, **When** the
   request is processed, **Then** it is rejected as invalid.

---

### User Story 4 - Placeholders cannot be tracked (Priority: P2)

Someone observing the upstream traffic over many requests must not be able to tell that
two requests mention the same person, and must learn nothing about a value from its
placeholder.

**Why this priority**: It is a constitutional guarantee (Principle V) and cheap to lose by
accident, but the product already functions for a single request without it.

**Independent Test**: Mask the same request many times and compare the placeholders
assigned to one value; inspect placeholders for any dependence on the value.

**Acceptance Scenarios**:

1. **Given** the same request masked 1,000 times, **When** the placeholder assigned to one
   value is compared across runs, **Then** it repeats no more often than chance allows
   (see SC-004).
2. **Given** a request with a single declared value, **When** it is masked repeatedly,
   **Then** the placeholder number still varies between runs.
3. **Given** two different values of the same type, **When** a request is masked, **Then**
   they receive different placeholders.
4. **Given** a request whose text already contains something that looks like a
   placeholder (for example the literal text `[EMPLOYEE_7]`), **When** the request is
   masked, **Then** no generated placeholder equals that text, and on restore that
   literal text is left untouched.

---

### User Story 5 - Safe failure and no leftovers (Priority: P3)

When the map is malformed or something goes wrong during masking, the caller gets a clear
rejection that does not repeat any of its data, nothing is produced for the upstream, and
the mapping does not outlive the request.

**Why this priority**: It protects against mistakes rather than enabling a new flow, but
Principles III, VI and VII make it mandatory before release.

**Independent Test**: Submit a set of invalid maps and a forced internal failure; verify
each produces a rejection, no masked output, and an error text free of input values.

**Acceptance Scenarios**:

1. **Given** an `x-opp` object that is not in the defined format, **When** the request is
   processed, **Then** it is rejected as invalid and no masked request is produced.
2. **Given** any rejection, **When** the error is inspected, **Then** it contains a fixed
   reason code and a position, and none of the declared values, row values or message
   text.
3. **Given** an internal failure in the middle of masking, **When** the request ends,
   **Then** no partially masked request is available for forwarding.
4. **Given** a request that has finished, successfully or not, **When** its mapping is
   looked for, **Then** it no longer exists.

---

### Edge Cases

- A declared value is empty or only whitespace: the request is rejected.
- The same value is declared twice with the same type: treated as one entity.
- The same value (ignoring letter case) is declared under two different types: rejected.
- A declared value is very short (for example "Al") and occurs inside other words: every
  occurrence is replaced, including inside longer words. Over-masking is accepted;
  leaking is not. This is documented for callers.
- Two declared values overlap partially in the text ("Ana Ruiz" and "Ruiz Corp" in
  "Ana Ruiz Corp"): the leftmost, longest match is replaced first; afterwards neither
  declared value remains in full.
- A declared value appears in tool-call arguments in escaped form (escaped quotes,
  escaped non-ASCII characters): it is still found and replaced.
- A declared value contains characters that are special in the rendered data block or in
  tool-call arguments (quotes, backslashes, line breaks): masking and restore both keep
  the surrounding structure well-formed.
- A masked field holds a number or a true/false value: it is masked as its text form.
  An empty (null) field stays empty under any action.
- A field in a data row holds a nested object or list: the request is rejected.
- A data block is declared but never referenced by a marker: it is not sent upstream.
- The same marker appears more than once: the block is rendered at each occurrence.
- A declared value is still present in the masked request after masking, for any reason
  (for example inside a property name): the request is rejected, nothing is forwarded.
- A declared value is hidden inside encoded content such as an embedded image: OPP cannot
  see it. This is a documented limit (Principle XII), not a guarantee.
- A declared value written with JSON escapes inside nested JSON beyond the masking depth
  is still decoded by the final leak check, so the request is rejected instead of
  forwarded.
- The response contains a placeholder OPP did not generate for this request: left as is.
- The response contains no placeholders: returned unchanged.

## Requirements *(mandatory)*

### Functional Requirements

**The map (`x-opp`)**

- **FR-001**: The caller MUST be able to attach one `x-opp` object to a chat request
  containing: `entities`, a list of sensitive values each with a `type` label and a
  `value`; and `data`, a set of named structured data blocks.
- **FR-002**: Each data block MUST consist of `rows` (a list of flat records) and
  `fields` (for each field name: an `action` of `mask`, `keep` or `drop`, and for `mask`
  an optional `type` label).
- **FR-003**: A type label MUST start with a letter and contain only uppercase letters,
  digits and underscores, up to 32 characters. Anything else is rejected.
- **FR-004**: A message references a data block with the marker `{{opp:data:NAME}}`,
  where `NAME` is the block's name. OPP MUST replace each marker with the processed block.
- **FR-005**: A request without `x-opp`, or with an empty one, MUST be left unchanged.
- **FR-006**: The `x-opp` object MUST never be part of the masked request.

**Masking**

- **FR-007**: OPP MUST replace every occurrence of every declared value in every text
  value of the outbound request: message content of all roles, all text parts of
  multi-part content, tool-call arguments, tool results, and any other text field.
- **FR-008**: Matching MUST be literal and ignore letter case. It MUST NOT depend on word
  boundaries. OPP performs no detection of undeclared values.
- **FR-009**: When declared values contain or overlap each other, the leftmost and then
  longest match MUST be replaced first.
- **FR-010**: Declared values MUST be found in tool-call arguments regardless of how
  characters are escaped there, and the arguments MUST remain well-formed after masking.
- **FR-011**: For each data block field: `mask` replaces the value with a placeholder of
  the rule's type (generic type `VALUE` if none is given); `keep` leaves the value as is;
  `drop` removes the field from every row.
- **FR-012**: A field with no declared action MUST be masked with the generic type
  `VALUE` in default mode, and MUST cause rejection of the request in strict mode. Strict
  mode is a deployment setting, off by default.
- **FR-013**: Values masked in a data block MUST join the request's mapping, so the same
  value receives the same placeholder in the block and in every message. When a value is
  met again under a different type label (in another field, or in a field after being
  declared as an entity), the first declaration wins and its placeholder is reused. A
  masked number or true/false cell is cell-only: it takes part in numbering and restore
  but not in matching, so its text is replaced only in its own cell. A masked string cell
  is matched like a declared entity, everywhere in the request; if a masked number's text
  is also a declared entity, the entity behavior wins.
- **FR-014**: Kept field values MUST still be subject to FR-007: if a kept value contains
  a declared value, that part is replaced.
- **FR-015**: A processed block MUST be rendered at its marker as a list of records with
  the remaining fields in their original order.
- **FR-016**: After masking, OPP MUST verify that no declared value, and no masked string
  field value, appears anywhere in the complete masked request. If one does, the request
  MUST be rejected and nothing made available for forwarding.

**Placeholders**

- **FR-017**: A placeholder MUST have the form `[TYPE_n]`: the caller's type label, an
  underscore, and a positive whole number without leading zeros.
- **FR-018**: Within one request, the same value MUST always receive the same
  placeholder, and different values MUST receive different placeholders.
- **FR-019**: Placeholder numbers MUST be assigned at random for every request, from a
  range wide enough to meet SC-004 even when only one value is declared. They MUST NOT
  follow declaration order or order of appearance.
- **FR-020**: A placeholder MUST NOT be computed from the value it replaces in any way.
- **FR-021**: A generated placeholder MUST NOT equal, in any form tolerated by FR-024,
  text that is already present in the request.

**Restore**

- **FR-022**: OPP MUST replace placeholders of the request's mapping with their real
  values in a complete response: message text and tool-call arguments, in every choice.
- **FR-023**: The restored value MUST be the value exactly as the caller declared it.
- **FR-024**: Restore MUST recognize these alterations of a placeholder: different letter
  case, missing brackets, a space instead of the underscore, and spaces inside the
  brackets. The last two are recognized only when both brackets are present, so ordinary
  prose such as "company 3" is never taken for a placeholder.
- **FR-025**: Restore MUST NOT treat a placeholder as matched when it is part of a longer
  number or word (`[EMPLOYEE_31]` is not `[EMPLOYEE_3]`).
- **FR-026**: A placeholder that is not in the request's mapping MUST be left untouched.
  OPP never invents a value.
- **FR-027**: Tool-call arguments MUST remain well-formed after restore, whatever
  characters the real value contains.

**Validation and failure**

- **FR-028**: A request MUST be rejected as invalid (400) when: `x-opp` is not in the
  defined format; an action is not `mask`, `keep` or `drop`; a type label is invalid; a
  value is empty or whitespace only; one value is declared under two types; a row field
  holds a nested object or list; a marker names an unknown block; or strict mode meets an
  undeclared field.
- **FR-029**: Every rejection MUST carry a fixed reason code from this list and a
  position (for example "entity 4" or "block 2, row 17"): `invalid_map`,
  `unknown_action`, `invalid_type`, `empty_value`, `conflicting_entity`,
  `invalid_field_value`, `unknown_block`, `undeclared_field`, `masking_failed`.
- **FR-030**: Rejections and any diagnostic output MUST NOT contain declared values, row
  values, field names, message text, or response text.
- **FR-031**: On any internal error during masking, no masked or partially masked request
  MUST be available for forwarding; the failure is reported as `masking_failed` (500).
- **FR-032**: The mapping between placeholders and values MUST exist only in memory for
  the duration of one request and MUST be erased when the request ends, on success and on
  failure. Nothing is written to storage.
- **FR-033**: The core MUST expose counts only (messages, entities, fields, rows) for
  later use in logs; never contents.

### Key Entities

- **Map (`x-opp`)**: What the caller declares for one request: the entity list and the
  named data blocks. Sent again with every request.
- **Entity**: One sensitive value and its caller-defined type label.
- **Data block**: A named table of flat records plus one rule per field.
- **Field rule**: The action for one field (`mask`, `keep`, `drop`) and, for `mask`, an
  optional type label.
- **Marker**: The text `{{opp:data:NAME}}` in a message, showing where a block appears.
- **Placeholder**: The typed stand-in `[TYPE_n]` for one value within one request.
- **Mapping**: The request-scoped, in-memory pairing of placeholders and real values;
  erased when the request ends.
- **Masked request**: The chat request as the upstream may see it: no `x-opp`, no
  declared values.
- **Restored response**: The upstream response with this request's placeholders replaced
  by real values.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: In the leak test set (multi-turn history, tool-call arguments, values that
  contain other values, repeated values, escaped values, structured blocks), a search of
  the complete masked request finds zero declared values and zero masked field values, in
  100% of cases.
- **SC-002**: For responses that use the request's placeholders unaltered, the restored
  response is identical to the response the upstream would have written with the real
  values, in 100% of test cases.
- **SC-003**: Each of the four tolerated placeholder alterations (case, missing brackets,
  space for underscore, inner spaces) is restored in 100% of test cases, with zero
  restorations of placeholders that are not in the mapping.
- **SC-004**: When the same request is masked 1,000 times, any given value receives the
  same placeholder in no more than 1% of pairs of runs, including when it is the only
  declared value.
- **SC-005**: 100% of invalid maps in the validation test set are rejected with the
  expected reason code, produce no masked request, and return error text containing zero
  characters of input values.
- **SC-006**: A request with 50 messages, 200 declared values and a 1,000-row data block
  is masked, and its response restored, with no delay a chat user would notice (under
  50 milliseconds added in total).
- **SC-007**: A developer who reads only the `x-opp` reference can write a valid map for
  a table with masked, kept and dropped fields on the first attempt.

## Assumptions

- The feature description was empty; the scope is the constitution's planned spec
  `001-masking-core`, confirmed by the user.
- Structured data blocks are carried inside `x-opp` and rendered at a marker (user
  decision). Field rules are not applied to arbitrary JSON found in messages; such text is
  still covered by entity masking (FR-007).
- Rendered blocks use the same record notation as the chat request itself (a JSON list of
  objects). Other renderings (tables, CSV) are out of scope.
- Rows are flat. Nested records are rejected rather than partially handled.
- Matching ignores letter case but nothing else: no accent folding, no whitespace
  normalization, no fuzzy matching. A caller that needs variants ("Ana Ruiz", "A. Ruiz")
  declares each as its own entity; they receive different placeholders. Grouping variants
  under one placeholder is out of scope.
- Substring matching without word boundaries is intended. Over-masking is preferred to
  leaking, and the README will tell callers to avoid very short values.
- Amounts, quantities, percentages and dates stay visible because the caller marks those
  fields `keep` (Principle IV). OPP does not classify fields itself; an undeclared field
  is masked or rejected.
- Strict mode is set per deployment, not per request. Its configuration variable is
  defined in `002-chat-completions-proxy`.
- Limits on request size, number of entities and number of rows belong to
  `002-chat-completions-proxy`.
- Constitution Principle XIV asks for leak tests against a mock upstream. This spec has
  no network layer, so its leak tests assert on the complete masked request, which is
  exactly what `002` will send. The mock-upstream form of the same tests arrives with
  `002`.
- Restoring streamed responses, including placeholders split across chunks, is
  `003-streaming-restore`. This spec restores complete responses only.
- Content OPP cannot read as text (embedded images, encoded files) is passed through
  unmasked and listed in the "what OPP does not protect" documentation.
- The README is part of this spec's definition of done (Principle XIII). This spec
  creates a first README limited to what exists: what OPP is, the internal-network
  warning, a note that no server is included yet, the `x-opp` map reference, and the
  "What OPP protects and what it does not" section. The remaining required sections
  (quickstart, integration examples, configuration table, deployment) and the voice
  section (spec 005) arrive with the specs that create those behaviors.
- A masked field that holds a number or true/false joins the mapping like any other
  value, so that value is then replaced everywhere in the request. Callers are told to
  `keep` or `drop` such fields unless that is what they want.

## Dependencies

Principle XI requires a written justification for any runtime dependency outside its
list. This spec introduces one, plus one optional feature of a listed dependency:

- **`getrandom`** (new runtime dependency). Principle V requires placeholder numbers that
  are random per request and cannot be predicted or linked. The standard library offers
  no supported way to obtain random numbers from the operating system. `getrandom` is the
  small, widely audited crate that does only that, and it is already pulled in indirectly
  by the TLS stack `reqwest` uses. Alternatives rejected: reading `/dev/urandom` by hand
  (not portable, more code to get wrong), misusing the standard library's hash seeding
  (not a documented randomness source), and the larger `rand` crate (more than is needed).
- **`serde_json` feature `preserve_order`**. Needed so that fields the caller sent keep
  their order in the outbound request and in rendered data blocks (FR-015), and so error
  positions such as "block 2" follow the caller's own order. It brings in `indexmap` as an
  indirect dependency.
