# TODO — provenance review

The vault was consolidated into nine domain research documents
(`vault/<domain>/<domain>-research.md`). The research documents use
`source: curated:realwor-session` and `confidence: medium` because they are
project/session syntheses; their **References and sources** sections list the
original source strings inherited from the underlying notes. No arXiv id, ISBN
or URL was invented.

The following underlying topics still need a human provenance check before
their claims are treated as independently verified (legacy ids shown for
traceability):

- [ ] Scientific Method — contained in `empirical-science-research`.
- [ ] Feynman Technique — contained in `cognitive-learning-research`.
- [ ] Human Design type/strategy/signature — contained in
  `symbolic-systems-research`.
- [ ] Human Design authority table — contained in `symbolic-systems-research`.
- [ ] Human Design profile/lines — contained in `symbolic-systems-research`.
- [ ] Human Design nine centers — contained in `symbolic-systems-research`.
- [ ] Human Design 64 gates — contained in `symbolic-systems-research`.
- [ ] Human Design incarnation cross — contained in
  `symbolic-systems-research`.
- [ ] Astrology Has No Particle Mechanism — conceptual synthesis in
  `meta-epistemology-research`.
- [ ] Human Design origin/bodygraph limits — primary origin text still needs
  verification; contained in `symbolic-systems-research`.

## Notes

- Checked topics with named standard textbooks, papers, or classical/primary
  texts keep those strings in the relevant research document's References
  section (for example CLRS for algorithms, Griffiths for physics, Vaswani et
  al. for transformers, Popper for falsifiability, and Brihat Parashara Hora
  Shastra for Vedic rules). No fake identifiers were added.
- `source` is required and non-empty for every entry. Load-time validation
  rejects an empty source, confidence or last_reviewed value.
- All nine research documents use `source: curated:realwor-session` to mark
  project/session curation rather than an external citation.
- For symbolic systems, `confidence` reflects internal consistency of the
  system described, not empirical truth. The symbolic research document
  carries an explicit not-an-empirical-causation note.
- Re-run `realwor knowledge lint` after any provenance edit.
