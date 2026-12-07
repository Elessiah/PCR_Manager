//! Flux TCP borné dans le temps : une échéance TOTALE par connexion (et non 10 s par lecture),
//! et un drapeau d'arrêt vérifié au moins tous les `TRANCHE`. Un client qui envoie un octet de
//! temps en temps ne peut donc ni garder une connexion indéfiniment, ni retarder l'arrêt.
//! Les erreurs rendues ne sont jamais `Interrupted`, que rustls et `std` réessaient sans fin.

use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Intervalle maximal entre deux vérifications de l'arrêt et de l'échéance.
pub const TRANCHE: Duration = Duration::from_millis(250);

pub struct FluxBorne {
    flux: TcpStream,
    echeance: Instant,
    arret: Option<Arc<AtomicBool>>,
}

impl FluxBorne {
    /// Le flux passe en mode bloquant (sur macOS, la socket acceptée hérite du mode non
    /// bloquant de l'écouteur).
    pub fn nouveau(
        flux: TcpStream,
        echeance: Instant,
        arret: Option<Arc<AtomicBool>>,
    ) -> io::Result<FluxBorne> {
        flux.set_nonblocking(false)?;
        Ok(FluxBorne {
            flux,
            echeance,
            arret,
        })
    }

    /// Temps restant avant l'échéance (au plus `TRANCHE`), ou erreur si l'arrêt est demandé
    /// ou l'échéance dépassée.
    fn tranche(&self) -> io::Result<Duration> {
        if self
            .arret
            .as_ref()
            .map(|a| a.load(Ordering::SeqCst))
            .unwrap_or(false)
        {
            return Err(io::Error::new(
                io::ErrorKind::ConnectionAborted,
                "arrêt demandé",
            ));
        }
        let reste = self.echeance.saturating_duration_since(Instant::now());
        if reste.is_zero() {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "délai total dépassé",
            ));
        }
        Ok(reste.min(TRANCHE))
    }
}

fn attente(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
    )
}

impl Read for FluxBorne {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            let t = self.tranche()?;
            self.flux.set_read_timeout(Some(t))?;
            match self.flux.read(buf) {
                Err(e) if attente(&e) => continue,
                r => return r,
            }
        }
    }
}

impl Write for FluxBorne {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        loop {
            let t = self.tranche()?;
            self.flux.set_write_timeout(Some(t))?;
            match self.flux.write(buf) {
                Err(e) if attente(&e) => continue,
                r => return r,
            }
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        self.flux.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    fn paire() -> (TcpStream, TcpStream) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let c = TcpStream::connect(l.local_addr().unwrap()).unwrap();
        let (s, _) = l.accept().unwrap();
        (s, c)
    }

    #[test]
    fn echeance_totale_malgre_un_octet_regulier() {
        let (s, mut c) = paire();
        let goutte = thread::spawn(move || {
            for _ in 0..40 {
                if c.write_all(b"a").is_err() {
                    break;
                }
                thread::sleep(Duration::from_millis(100));
            }
        });
        let debut = Instant::now();
        let mut f = FluxBorne::nouveau(s, debut + Duration::from_millis(600), None).unwrap();
        let mut tampon = [0u8; 1];
        let err = loop {
            match f.read(&mut tampon) {
                Ok(0) => panic!("fermeture inattendue"),
                Ok(_) => {}
                Err(e) => break e,
            }
        };
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);
        assert!(debut.elapsed() < Duration::from_millis(1500));
        drop(f);
        goutte.join().unwrap();
    }

    #[test]
    fn arret_interrompt_une_lecture_bloquee() {
        let (s, _c) = paire();
        let arret = Arc::new(AtomicBool::new(false));
        let mut f = FluxBorne::nouveau(
            s,
            Instant::now() + Duration::from_secs(60),
            Some(arret.clone()),
        )
        .unwrap();
        let a2 = arret.clone();
        let declencheur = thread::spawn(move || {
            thread::sleep(Duration::from_millis(300));
            a2.store(true, Ordering::SeqCst);
        });
        let debut = Instant::now();
        let err = f.read(&mut [0u8; 8]).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::ConnectionAborted);
        assert!(debut.elapsed() < Duration::from_secs(2));
        declencheur.join().unwrap();
    }

    #[test]
    fn lecture_normale() {
        let (s, mut c) = paire();
        c.write_all(b"bonjour").unwrap();
        let mut f = FluxBorne::nouveau(s, Instant::now() + Duration::from_secs(5), None).unwrap();
        let mut t = [0u8; 7];
        f.read_exact(&mut t).unwrap();
        assert_eq!(&t, b"bonjour");
        f.write_all(b"ok").unwrap();
        let mut r = [0u8; 2];
        c.read_exact(&mut r).unwrap();
        assert_eq!(&r, b"ok");
    }
}
