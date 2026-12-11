//! An embedding model of your own, used by a tool to find the closest document.
//! Run with `cargo run --example embeddings`.

#![expect(
    clippy::unused_async_trait_impl,
    reason = "the stand-ins for models answer at once"
)]

use intellect::{Embed, Error};

// ANCHOR: embed
/// Stands in for an embedding model: a text's vector counts the letters a to z in it.
struct Letters;

impl Embed for Letters {
    async fn embed(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, Error> {
        let vector = |text: &str| {
            let mut counts = vec![0.0; 26];
            for byte in text
                .to_ascii_lowercase()
                .bytes()
                .filter(u8::is_ascii_lowercase)
            {
                counts[usize::from(byte - b'a')] += 1.0;
            }
            counts
        };
        Ok(texts.iter().map(|text| vector(text)).collect())
    }
}
// ANCHOR_END: embed

// ANCHOR: cosine
/// How alike two vectors point: 1 for the same direction, 0 for none in common.
fn cosine(a: &[f32], b: &[f32]) -> f32 {
    let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let norm = |v: &[f32]| v.iter().map(|x| x * x).sum::<f32>().sqrt();
    dot / (norm(a) * norm(b))
}
// ANCHOR_END: cosine

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    // ANCHOR: search
    let documents = ["zebra zoo", "coffee and tea", "a quiet library"];
    let vectors = Letters.embed(&documents).await?;
    assert_eq!(vectors.len(), documents.len());

    let query = &Letters.embed(&["toffee tea"]).await?[0];
    let best = (0..documents.len())
        .max_by(|&a, &b| cosine(query, &vectors[a]).total_cmp(&cosine(query, &vectors[b])))
        .unwrap();
    assert_eq!(documents[best], "coffee and tea");
    // ANCHOR_END: search
    println!("closest: {}", documents[best]);
    Ok(())
}
