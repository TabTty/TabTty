# Domain docs

## Layout

TabTty uses a single-context layout.

- Glossary: `GLOSSARY.md` at the repository root.
- Architecture decision records: `docs/adr/`.

## Consumer rules

- Before exploring or designing code, read the glossary and ADRs relevant to
  the area being changed.
- If these documents do not exist, proceed silently.
- Use the domain-modeling skill to document terms and design decisions when
  they are resolved.
- Use the glossary vocabulary in issues, designs, code, and tests.
- If a proposal contradicts an existing ADR, identify the ADR and explain
  why the decision should be reconsidered.

## Keeping documentation current

- Describe TabTty behavior directly. Keep comparisons, source observations and
  names of reference products in `docs/research/`. Name platforms, components
  and integration targets where needed to build, configure or use TabTty.
- Describe the active decision, its rationale and consequences in the relevant
  ADR. Keep each topic in one place and link to the behavior and checks it governs.
- Describe the implemented behavior directly in guides and specifications.
  Keep discussions, migration stories and implementation milestones out of
  these documents. Label acceptance criteria and unverified cases explicitly.
- Update the English and Japanese versions together. Check the glossary,
  examples, settings defaults, UI labels and links against the same code.
- Attribute measurements to their actual build and workload. Preserve raw
  evidence and distinguish it from claims about the current source tree.
