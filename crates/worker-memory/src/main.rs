//! Route allocation growth through the exported budget hooks. No change to
//! indexes, imports or the maximum memory of other package entry points.
use std::{convert::Infallible, env, fs};
use wasm_encoder::{
    CodeSection, Instruction, Module,
    reencode::{Error, Reencode},
};
use wasmparser::{FunctionBody, Parser, Payload};

struct Guard {
    before: u32,
    after: u32,
    count: usize,
}

fn main() {
    let path = env::args_os().nth(1).expect("a Wasm module");
    let input = fs::read(&path).unwrap();
    let (mut before, mut after) = (None, None);
    for section in Parser::new(0).parse_all(&input) {
        if let Payload::ExportSection(exports) = section.unwrap() {
            for export in exports {
                let export = export.unwrap();
                match export.name {
                    "before_growth" => before = Some(export.index),
                    "after_growth" => after = Some(export.index),
                    _ => {}
                }
            }
        }
    }
    let mut guard = Guard {
        before: before.unwrap(),
        after: after.unwrap(),
        count: 0,
    };
    let mut module = Module::new();
    guard
        .parse_core_module(&mut module, Parser::new(0), &input)
        .unwrap();
    assert!(guard.count > 0, "no memory.grow in input");
    fs::write(path, module.finish()).unwrap();
}

impl Reencode for Guard {
    type Error = Infallible;

    fn parse_function_body(
        &mut self,
        code: &mut CodeSection,
        body: FunctionBody<'_>,
    ) -> Result<(), Error<Self::Error>> {
        let mut output = self.new_function_with_parsed_locals(&body)?;
        let mut input = body.get_operators_reader()?;
        while !input.eof() {
            let instruction = self.parse_instruction(&mut input)?;
            if let Instruction::MemoryGrow(memory) = instruction {
                assert_eq!(memory, 0);
                self.count += 1;
                output.instruction(&Instruction::Call(self.before));
                output.instruction(&instruction);
                output.instruction(&Instruction::Call(self.after));
            } else {
                output.instruction(&instruction);
            }
        }
        code.function(&output);
        Ok(())
    }
}
