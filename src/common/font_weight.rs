// Noto Sans Myanmar has Medium but no SemiBold. Pango otherwise rounds
// a 600 heading up to Bold. Keep the existing family and fallback order.
pub fn needs_medium(text: &str) -> bool {
    text.chars().any(|ch| {
        matches!(ch, '\u{1000}'..='\u{109f}' | '\u{a9e0}'..='\u{a9ff}' | '\u{aa60}'..='\u{aa7f}' | '\u{116d0}'..='\u{116ff}')
    })
}
