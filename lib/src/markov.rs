/*
 * SPDX-FileCopyrightText: 2025 SyoBoN <syobon@syobon.net>
 *
 * SPDX-License-Identifier: UPL-1.0
 */

use std::{fs::File, io::Write, path::Path};

use anyhow::Context;
use fxhash::FxHashMap;
use rand::seq::IndexedRandom;
use rkyv::{Archive, Deserialize, Serialize, rancor};
use vaporetto::{Model, Predictor, Sentence};

const MODEL: &[u8] = include_bytes!("../assets/bccwj-luw.model");

pub struct MarkovBuilder {
    predictor: Predictor,
    model: MarkovModel,
}

pub struct MarkovGenerator {
    current: Token,
    model: Option<MarkovModel>,
}

pub type MarkovModel = FxHashMap<Token, FxHashMap<Token, u32>>;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Archive, Deserialize, Serialize)]
#[rkyv(compare(PartialEq), derive(Hash, PartialEq, Eq))]
pub enum Token {
    Bos,
    Word(String),
    Eos,
}

impl Default for MarkovGenerator {
    fn default() -> Self {
        Self::new()
    }
}

impl MarkovGenerator {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            current: Token::Bos,
            model: None,
        }
    }

    #[must_use]
    pub const fn from_model(model: MarkovModel) -> Self {
        Self {
            current: Token::Bos,
            model: Some(model),
        }
    }

    pub fn from_bincode(data: &[u8]) -> anyhow::Result<Self> {
        let data =
            rkyv::from_bytes::<_, rancor::Error>(data).context("Failed to decode the file")?;
        Ok(Self {
            current: Token::Bos,
            model: Some(data),
        })
    }

    pub fn from_file<P: AsRef<Path>>(f: P) -> anyhow::Result<Self> {
        let data = std::fs::read(f).context("Failed to open the file")?;
        Self::from_bincode(&data)
    }

    pub fn set_model(&mut self, model: MarkovModel) {
        self.model = Some(model);
    }

    #[must_use]
    pub fn get_data(&self) -> Option<MarkovModel> {
        self.model.clone()
    }

    pub fn set_start(&mut self, token: Option<String>) -> anyhow::Result<()> {
        let Some(token) = token else {
            self.current = Token::Bos;
            return Ok(());
        };

        let token = Token::Word(token);
        if !self
            .model
            .as_ref()
            .is_some_and(|data| data.contains_key(&token))
        {
            anyhow::bail!("The model does not have such key");
        }
        self.current = token;
        Ok(())
    }

    fn generate_next(&mut self) -> anyhow::Result<Token> {
        let Some(data) = self.model.as_ref() else {
            anyhow::bail!("The model is not initialized yet");
        };
        let Some(next_candidate) = data.get(&self.current) else {
            return Ok(Token::Eos);
        };

        let next = next_candidate
            .iter()
            .collect::<Vec<(&Token, &u32)>>()
            .choose_weighted(&mut rand::rng(), |item| item.1)
            .unwrap()
            .0
            .clone();
        self.current = next.clone();
        Ok(next)
    }

    pub fn generate(&mut self) -> anyhow::Result<Vec<String>> {
        let mut text = Vec::new();
        if let Token::Word(starting_word) = self.current.clone() {
            text.push(starting_word);
        }
        while let Token::Word(word) = self.generate_next()? {
            text.push(word);
        }
        Ok(text)
    }
}

impl Default for MarkovBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl MarkovBuilder {
    #[must_use]
    pub fn new() -> Self {
        let model = Model::read_slice(MODEL).unwrap().0;
        let predictor = Predictor::new(model, false).unwrap();
        Self::from_predictor(predictor)
    }

    #[must_use]
    pub fn from_predictor(predictor: Predictor) -> Self {
        Self {
            predictor,
            model: FxHashMap::default(),
        }
    }

    pub fn learn_one(&mut self, text: &str) {
        let mut s = Sentence::default();
        _ = s.update_raw(text); // Ignore errors
        self.predictor.predict(&mut s);
        let tokens = s
            .iter_tokens()
            .map(|t| Token::Word(t.surface().to_owned()))
            .chain(std::iter::once(Token::Eos));

        let mut prev = Token::Bos;
        for token in tokens {
            if let Some(c1) = self.model.get_mut(&prev) {
                if let Some(c2) = c1.get_mut(&token) {
                    *c2 += 1;
                } else {
                    c1.insert(token.clone(), 1);
                }
            } else {
                let mut new = FxHashMap::default();
                new.insert(token.clone(), 1);
                self.model.insert(prev.clone(), new);
            }

            prev = token;
        }
    }

    pub fn learn_many(&mut self, texts: &[String]) {
        for text in texts {
            self.learn_one(text);
        }
    }

    #[must_use]
    pub fn build(self) -> MarkovModel {
        self.model
    }
}

pub fn encode_model(model: &MarkovModel) -> anyhow::Result<Vec<u8>> {
    let data = rkyv::to_bytes::<rancor::Error>(model).context("Failed to serialize the model")?;
    Ok(data.into_vec())
}

pub fn save_model<P: AsRef<Path>>(model: &MarkovModel, path: P) -> anyhow::Result<()> {
    let data = rkyv::to_bytes::<rancor::Error>(model).context("Failed to serialize the model")?;

    let mut f = File::create(path).context("Failed to write into the file")?;
    f.write(data.as_slice())
        .context("Failed to write into the file")?;
    Ok(())
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn test_serde() {
        let mut builder = MarkovBuilder::new();
        builder.learn_one("これはサンプルです。");
        builder.learn_one("これもまたサンプルです。");
        let model = builder.build();

        let archived = encode_model(&model).unwrap();

        let restored = MarkovGenerator::from_bincode(&archived)
            .unwrap()
            .model
            .unwrap();

        assert_eq!(model, restored);
    }
}
