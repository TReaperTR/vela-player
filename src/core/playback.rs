//! Oynatıcının saf karar yardımcıları (birim testlerle doğrulanabilir).

/// Oynatmanın bitip bitmediğine karar verir.
///
/// mpv dosya sonunda önce `pause=true`, sonra `eof-reached=true` bildirebilir.
/// Bu yüzden EOF durumu `playing` alanından bağımsız değerlendirilir; aksi hâlde
/// duraklama sinyali bitişi yutabilir. Kısa videolar (< 1,5 sn) da EOF ile biter.
pub fn should_finish_playback(
    eof: bool,
    playing: bool,
    has_error: bool,
    already_ended: bool,
    ready: bool,
    duration_ms: i64,
    position_ms: i64,
) -> bool {
    if already_ended || has_error || !ready {
        return false;
    }
    if eof {
        return true;
    }
    playing && duration_ms > 1500 && position_ms >= duration_ms - 360
}
