//! Diagnostic réseau de la saisie depuis le téléphone (lot P1 de `docs/saisie-telephone.md`).
//!
//! Programme séparé de l'application : il n'a accès à aucune donnée (ni base, ni Trousseau, ni
//! dossier de l'application). Il crée des autorités locales jetables, sert une page de tests
//! techniques au téléphone et s'arrête à la demande.

pub mod borne;
pub mod certificats;
pub mod http;
pub mod profil;
pub mod reseau;
pub mod serveur;
pub mod web;
