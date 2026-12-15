# Fixtures des tests Rust

Données entièrement fictives. Les codes ci-dessous sont des valeurs de test, pas des secrets.

| Fichier | Contenu | Code |
|---|---|---|
| `pcr_v1_sqlcipher4.db` | Base SQLCipher 4 d'une ancienne version (`db.rs`, compatibilité des bases) | `fixture-key` (`db.rs`) |
| `sauvegarde_pcrexp01.pcrexp` | Sauvegarde `PCREXP01` (1.6, avant le lot Q), base64 | `FIXTR-V1AB2` |
| `sauvegarde_pcrexp02.pcrexp` | Sauvegarde `PCREXP02` (lot Q), base64 | `FIXTR-V2CD3` |
| `sauvegarde_pcrexp03.pcrexp` | Sauvegarde `PCREXP03` (lot S), base64, un document joint | `FXTR-V3EF-GH4J-K5MN` |
| `sauvegarde_v1_9_0_demo.pcrexp` | Sauvegarde `PCREXP03` écrite par la **1.9.0 (macOS)**, octet pour octet (lot W6) | `DEMV-9TST-W6FX-K7MP` |

## `sauvegarde_v1_9_0_demo.pcrexp` (lot W6)

Générée le 15/12/2026, sous Windows 11, par le code du tag `v1.9.0` (dernière version macOS ; le
format ne dépend pas du système), à partir des seules données de démonstration :
`src-tauri/src/seed_demo.sql` de la 1.9.0 (inséré par `run_migrations` en debug) puis
`sauvegarde_v1_9_0_complement.sql` (second établissement, visites à durée ou à péremption,
évaluation, CQ externe planifié, 5 documents joints aux contenus fictifs). Testée par
`src-tauri/src/commands/export_import_fixture_v1_9_0_tests.rs`.

`sauvegarde_v1_9_0_generateur.patch` ajoute au tag un test ignoré (`generer_fixture_v1_9_0`) et
extrait sans la modifier la lecture de la base de `data_export_encrypted`
(`lire_base_pour_export`) ; l'écriture chiffrée est celle de la 1.9.0
(`sauvegarde_flux::ecrire_export_en_cours`). Rien n'est commité dans le tag :

```bash
git worktree add --detach ../w6-v190 v1.9.0
cd ../w6-v190 && git apply <dépôt>/src-tauri/tests/fixtures/sauvegarde_v1_9_0_generateur.patch
PERL=C:/Strawberry/perl/bin/perl.exe CARGO_TARGET_DIR=C:/work/PCR_Manager-target-v190 \
PCR_FIXTURE_W6_SORTIE=<dépôt>/src-tauri/tests/fixtures/sauvegarde_v1_9_0_demo.pcrexp \
PCR_FIXTURE_W6_COMPLEMENT=<dépôt>/src-tauri/tests/fixtures/sauvegarde_v1_9_0_complement.sql \
cargo test --manifest-path src-tauri/Cargo.toml generer_fixture_v1_9_0 -- --ignored
```

La commande doit tourner en **debug** (`cargo test` sans `--release`) : c'est en debug que
`run_migrations` insère `seed_demo.sql`, sur lequel s'appuie le complément ; le générateur
vérifie que le seed est présent avant d'appliquer le complément.

Le générateur ne refait pas les deux contrôles que `data_export_encrypted` (1.9.0) passe avant la
compression (taille `MAX_JSON_DEC`, `verifier_valeurs_json`) ; la lecture de la fixture par le code
actuel les refait avec les mêmes fonctions, inchangées depuis la 1.9.0 : la 1.9.0 aurait donc
accepté cet export. Pour une fixture plus grosse, les ajouter au générateur.

La fixture d'une version publiée ne se régénère jamais : chaque génération donne un autre fichier
(sel, nonces, date d'export), et c'est le fichier commité qui garantit la reprise.
