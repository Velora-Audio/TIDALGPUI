//! A fila entre o motor e a thread de render de um dispositivo exclusivo.
//!
//! O motor acrescenta bytes no formato do dispositivo e espera enquanto a fila
//! está cheia e o dispositivo toca; a thread de render os toma um período por
//! vez e toca silêncio onde a fila seca.
//!
//! Portado verbatim do TidalFast (ruling da F5). Nesta fase a saída exclusiva
//! escreve no PCM de forma síncrona (o contrato [`crate::Output`] é push com
//! entrega imediata), então o anel não está fiado ainda — fica aqui como a
//! primitiva da fila, com seus testes verdes, para o caminho com thread.

use std::collections::VecDeque;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// O que o motor e a thread de render compartilham.
#[derive(Default)]
pub(super) struct Shared {
    ring: Mutex<Ring>,
    pub changed: Condvar,
}

#[derive(Default)]
pub(super) struct Ring {
    pub data: VecDeque<u8>,
    pub playing: bool,
    pub closing: bool,
    /// Um ganho para o controle próprio de volume do dispositivo, a aplicar.
    pub volume: Option<f64>,
    pub failed: Option<String>,
    /// Bytes enfileirados antes de o dispositivo começar a pedir som, para
    /// não começar numa fila com um pacote e depois secar.
    pub start_at: usize,
    /// Um drain espera: começa mesmo com menos de `start_at`.
    pub draining: bool,
}

/// Quanto um dispositivo com fila de `capacity` bytes espera antes de
/// começar: metade da fila, em frames inteiros.
pub(super) fn start_at(capacity: usize, block: usize) -> usize {
    capacity / 2 / block.max(1) * block.max(1)
}

impl Ring {
    /// Se um dispositivo que ainda não começou deve começar agora.
    pub fn ready_to_start(&self) -> bool {
        self.playing && (self.draining || self.data.len() >= self.start_at)
    }
}

impl Shared {
    /// Uma fila que liga seu dispositivo uma vez com `start_at` bytes.
    #[cfg(test)]
    pub fn starting_at(start_at: usize) -> Self {
        let shared = Self::default();
        shared.lock().start_at = start_at;
        shared
    }

    pub fn lock(&self) -> MutexGuard<'_, Ring> {
        self.ring.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn change(&self, change: impl FnOnce(&mut Ring)) {
        change(&mut self.lock());
        self.changed.notify_all();
    }

    /// Enfileira `bytes`, depois espera enquanto mais de `capacity` está
    /// enfileirado e o dispositivo toca. Um erro significa que o dispositivo
    /// se perdeu.
    pub fn write(&self, bytes: &[u8], capacity: usize) -> Result<(), String> {
        let mut ring = self.lock();
        if let Some(failed) = &ring.failed {
            return Err(failed.clone());
        }
        ring.data.extend(bytes);
        // A thread de render pode estar esperando o bastante para começar.
        self.changed.notify_all();
        while ring.data.len() > capacity && ring.playing && ring.failed.is_none() {
            ring = self
                .changed
                .wait_timeout(ring, Duration::from_millis(50))
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        match &ring.failed {
            Some(failed) => Err(failed.clone()),
            None => Ok(()),
        }
    }

    /// Espera até a fila chegar ao dispositivo, no máximo `timeout`. Verdade
    /// quando chegou e o dispositivo ainda toca — o chamador deve esperar
    /// ainda o buffer próprio do dispositivo.
    pub fn drain(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut ring = self.lock();
        ring.draining = true;
        self.changed.notify_all();
        while !ring.data.is_empty() && ring.playing && ring.failed.is_none() {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                // Desistiu: um próximo start espera uma fila própria de novo.
                ring.draining = false;
                return false;
            }
            ring = self
                .changed
                .wait_timeout(ring, left.min(Duration::from_millis(50)))
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        ring.draining = false;
        ring.playing && ring.failed.is_none()
    }

    /// Enche `out` da frente da fila, em frames inteiros de `block` bytes, e
    /// silêncio depois. Devolve quantos bytes eram música.
    pub fn take_into(&self, out: &mut [u8], block: usize) -> usize {
        let take = {
            let mut ring = self.lock();
            let take = ring.data.len().min(out.len()) / block * block;
            for (to, from) in out.iter_mut().zip(ring.data.drain(..take)) {
                *to = from;
            }
            take
        };
        out[take..].fill(0);
        self.changed.notify_all();
        take
    }

    /// Registra que o dispositivo se foi e descarta o que estava para ele.
    pub fn fail(&self, message: String) {
        self.change(|ring| {
            ring.failed = Some(message);
            ring.data.clear();
        });
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[test]
    fn take_fills_whole_frames_then_silence() {
        let shared = Shared::default();
        shared.write(&[1, 2, 3, 4, 5, 6, 7], 100).unwrap();
        let mut out = [9u8; 8];
        assert_eq!(shared.take_into(&mut out, 2), 6);
        assert_eq!(out, [1, 2, 3, 4, 5, 6, 0, 0]);
        assert_eq!(shared.lock().data.len(), 1);
    }

    #[test]
    fn a_failed_device_refuses_writes() {
        let shared = Shared::default();
        shared.fail("gone".into());
        assert_eq!(shared.write(&[0; 4], 100), Err("gone".into()));
        assert!(!shared.drain(Duration::from_millis(10)));
    }

    /// Um dispositivo espera uma fila própria antes de começar, para não
    /// começar num pacote e tocar silêncio entre os próximos; um drain o
    /// liga no que restar.
    #[test]
    fn a_device_starts_on_a_full_enough_queue_or_a_drain() {
        let shared = Arc::new(Shared::starting_at(8));
        shared.change(|ring| ring.playing = true);
        shared.write(&[1; 4], 100).unwrap();
        assert!(!shared.lock().ready_to_start());
        shared.write(&[1; 4], 100).unwrap();
        assert!(shared.lock().ready_to_start());
        shared.change(|ring| ring.data.truncate(2));
        assert!(!shared.lock().ready_to_start());
        let render = Arc::clone(&shared);
        let device = std::thread::spawn(move || {
            let mut ring = render.lock();
            while !ring.ready_to_start() {
                ring = render.changed.wait(ring).unwrap();
            }
            drop(ring);
            let mut out = [0u8; 4];
            render.take_into(&mut out, 2);
        });
        assert!(shared.drain(Duration::from_secs(5)));
        device.join().unwrap();
        assert!(!shared.lock().draining);
    }

    /// Um drain que esgota o tempo (o dispositivo parou de tomar som) não
    /// deixa a fila marcada como drenando — o que ligaria o dispositivo
    /// depois no pouco que restou e tocaria silêncio em seguida.
    #[test]
    fn a_drain_that_gives_up_leaves_the_start_threshold_in_place() {
        let shared = Shared::starting_at(8);
        shared.change(|ring| ring.playing = true);
        shared.write(&[1; 4], 100).unwrap();
        assert!(!shared.drain(Duration::from_millis(20)));
        assert!(!shared.lock().draining);
        assert!(!shared.lock().ready_to_start());
    }
}
