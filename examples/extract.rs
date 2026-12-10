//! A data extractor: text in, a typed value out.
//!
//! The model is told the shape of [`Invoice`], worked out from the type, and its answer is
//! read back into one. Give the text on standard input, or none to use the sample:
//!
//! ```sh
//! INTELLECT_URL=https://api.anthropic.com/v1/ INTELLECT_MODEL=claude-haiku-5-5 \
//!     INTELLECT_KEY=... cargo run --example extract --features completions,schemars < invoice.txt
//! ```

use std::env;
use std::error::Error;
use std::io::{IsTerminal, Read, stdin};

use intellect::{Agent, Completions, Thread};
use schemars::JsonSchema;
use serde::Deserialize;

/// An invoice, as far as the text says.
#[derive(Debug, Deserialize, JsonSchema)]
struct Invoice {
    /// The invoice's number, as printed.
    number: String,
    /// Who sent the invoice.
    seller: String,
    /// Who is to pay it.
    buyer: String,
    /// The day it was issued, as YYYY-MM-DD.
    issued: String,
    /// The day payment is due, as YYYY-MM-DD, when the text gives one.
    due: Option<String>,
    /// The currency's three-letter ISO code.
    currency: String,
    /// What was sold.
    lines: Vec<Line>,
    /// The amount to pay, tax included.
    total: f64,
}

/// One line of an invoice.
#[derive(Debug, Deserialize, JsonSchema)]
struct Line {
    /// What was sold.
    description: String,
    /// How many.
    quantity: f64,
    /// The price of one, before tax.
    unit_price: f64,
}

const SAMPLE: &str = "\
Northwind Paper Co.                                   INVOICE No. 2026-0417
12 Mill Lane, Leeds                                   Date: 3 December 2026

Bill to: Harbour Books Ltd, 4 Quay Street, Bristol

  40 x A4 paper, 500 sheets         @ 4.20 GBP
   6 x Toner cartridge, black       @ 38.00 GBP
   1 x Delivery                     @ 12.50 GBP

Subtotal 408.50 GBP, VAT 20% 81.70 GBP, total due 490.20 GBP.
Payment within 30 days of the invoice date.";

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn Error>> {
    let variable = |name: &str| env::var(name).map_err(|_| format!("{name} is not set"));
    let model = Completions::new(variable("INTELLECT_URL")?, variable("INTELLECT_MODEL")?)
        .api_key(variable("INTELLECT_KEY")?);

    let mut text = String::new();
    if !stdin().is_terminal() {
        stdin().read_to_string(&mut text)?;
    }
    if text.trim().is_empty() {
        SAMPLE.clone_into(&mut text);
    }

    let agent = Agent::new(model).system(
        "Read the invoice the person gives and report what it says. Work out a date the text \
         only describes, such as a number of days after another date.",
    );
    let mut thread = Thread::new();
    thread.user(text);
    let invoice: Invoice = agent.extract(&mut thread).await?;

    // The answer is an ordinary struct, so the program can use it and check it.
    println!("invoice {} of {}", invoice.number, invoice.issued);
    println!("from {} to {}", invoice.seller, invoice.buyer);
    for line in &invoice.lines {
        println!(
            "  {} x {} at {:.2}",
            line.quantity, line.description, line.unit_price
        );
    }
    let before_tax: f64 = invoice
        .lines
        .iter()
        .map(|line| line.quantity * line.unit_price)
        .sum();
    let currency = &invoice.currency;
    println!(
        "before tax {before_tax:.2} {currency}, to pay {:.2} {currency}",
        invoice.total
    );
    println!(
        "due {}",
        invoice.due.as_deref().unwrap_or("at no stated date")
    );
    Ok(())
}
