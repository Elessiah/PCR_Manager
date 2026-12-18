"""Génère les installeurs NSIS factices de src/test/signature-windows-ps.test.ts.

Fichiers produits (déterministes, aucune vraie signature, aucune donnée) :
  nsis-cible.bin    « pcr-manager.exe » du build (PE factice, marqueur UNK de Tauri)
  nsis-valide.bin   installeur : en-tête, petits blocs, un leurre qui diffère d'un octet, puis
                    l'exécutable patché (NSS) suivi d'une table de certificats factice
  nsis-double.bin   même installeur où l'exécutable patché figure deux fois
Données « solides » en LZMA1 brut avec marqueur de fin, comme `SetCompressor /SOLID lzma`.

  python -I src/test/fixtures/generer-nsis-signature.py
"""
import hashlib
import lzma
import os
import random
import struct

ICI = os.path.dirname(os.path.abspath(__file__))
rng = random.Random(20261218)


def octets(n):
    return bytes(rng.getrandbits(8) for _ in range(n))


def pe_factice(taille):
    # Contenu semi-répétitif : le flux LZMA mêle littéraux, correspondances et répétitions.
    morceaux = [octets(rng.randint(1, 40)) for _ in range(30)]
    corps = bytearray()
    while len(corps) < taille:
        corps += rng.choice(morceaux) if rng.random() < 0.7 else octets(rng.randint(1, 300))
    corps = corps[:taille]
    corps[0:2] = b'MZ'
    struct.pack_into('<I', corps, 0x3C, 0x80)
    corps[0x80:0x84] = b'PE\0\0'
    struct.pack_into('<H', corps, 0x80 + 24, 0x20B)
    struct.pack_into('<I', corps, 0x80 + 24 + 64, 0)  # somme de contrôle
    struct.pack_into('<II', corps, 0x80 + 24 + 112 + 32, 0, 0)  # répertoire « sécurité »
    corps[5000:5027] = b'__TAURI_BUNDLE_TYPE_VAR_UNK'
    return bytes(corps)


def signe(cible):
    pe = bytearray(cible)
    pe[5000:5027] = b'__TAURI_BUNDLE_TYPE_VAR_NSS'
    certificats = octets(1496)
    struct.pack_into('<I', pe, 0x80 + 24 + 64, 0x1234ABCD)
    struct.pack_into('<II', pe, 0x80 + 24 + 112 + 32, len(cible), len(certificats))
    return bytes(pe) + certificats


def installeur(blocs):
    entete = octets(700)
    donnees = b''.join(struct.pack('<I', len(b)) + b for b in [entete] + blocs)
    filtre = {'id': lzma.FILTER_LZMA1, 'lc': 3, 'lp': 0, 'pb': 2, 'dict_size': 1 << 16}
    flux = lzma.compress(donnees, format=lzma.FORMAT_RAW, filters=[filtre])
    proprietes = bytes([(2 * 5 + 0) * 9 + 3]) + struct.pack('<I', 1 << 16)
    archive = proprietes + flux
    taille = 28 + len(archive) + 4
    premier = struct.pack('<II12sII', 0, 0xDEADBEEF, b'NullsoftInst', len(entete), taille)
    souche = b'MZ' + bytes(1022)
    return souche + premier + archive + b'CRC!' + octets(64)


cible = pe_factice(20_000)
livre = signe(cible)
leurre = bytearray(livre)
leurre[15_000] ^= 0xFF
petits = [b'MZ' + octets(3000), b'BM' + octets(2000)]
for nom, contenu in (
    ('nsis-cible.bin', cible),
    ('nsis-valide.bin', installeur(petits + [bytes(leurre), livre])),
    ('nsis-double.bin', installeur(petits + [livre, livre])),
):
    with open(os.path.join(ICI, nom), 'wb') as f:
        f.write(contenu)
print('SHA-256 de l\'exécutable livré :', hashlib.sha256(livre).hexdigest().upper())
