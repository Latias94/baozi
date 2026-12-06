use super::*;

type Branch = (usize, bool);

#[derive(Default)]
pub(super) struct Definitions<'ast> {
    branch: Vec<Branch>,
    owner: Option<usize>,
    names: BTreeMap<Cow<'ast, str>, Vec<usize>>,
    dynamic: Vec<Cow<'ast, str>>,
    nodes: Vec<Definition>,
}

struct Definition {
    span: TextSpan,
    branch: Vec<Branch>,
    edges: Vec<(usize, TextSpan)>,
}

impl<'ast> Analyzer<'ast, '_, '_, '_> {
    pub(super) fn in_branch<T>(
        &mut self,
        span: TextSpan,
        yes: bool,
        visit: impl FnOnce(&mut Self) -> Result<T, TextError>,
    ) -> Result<T, TextError> {
        push(&mut self.definitions.branch, (span.start, yes), self.ledger)?;
        let result = visit(self);
        self.definitions.branch.pop();
        result
    }

    pub(super) fn collect_definition(&mut self, token: Token) -> Result<(), TextError> {
        if self.out.fail_fast {
            return Ok(());
        }
        let name = self.decoded_name(token)?;
        let defs = &mut self.definitions;
        if name.contains(['{', '}']) {
            push(&mut defs.dynamic, name, self.ledger)?;
            return Ok(());
        }
        let id = defs.nodes.len();
        self.ledger
            .charge_buffer(defs.branch.len(), size_of::<Branch>())?;
        push(
            &mut defs.nodes,
            Definition {
                span: token.span,
                branch: defs.branch.clone(),
                edges: Vec::new(),
            },
            self.ledger,
        )?;
        if !defs.names.contains_key(name.as_ref()) {
            charge_map_entry::<Cow<'_, str>, Vec<usize>>(self.ledger)?;
        }
        push(defs.names.entry(name).or_default(), id, self.ledger)?;
        Ok(())
    }

    pub(super) fn with_definition<T>(
        &mut self,
        span: TextSpan,
        visit: impl FnOnce(&mut Self) -> Result<T, TextError>,
    ) -> Result<T, TextError> {
        let previous = self.definitions.owner;
        self.definitions.owner = self
            .definitions
            .nodes
            .binary_search_by_key(&span.start, |node| node.span.start)
            .ok();
        let result = visit(self);
        self.definitions.owner = previous;
        result
    }

    pub(super) fn definition_reference(&mut self, token: Token) -> Result<(), TextError> {
        if self.out.fail_fast {
            return Ok(());
        }
        let name = self.decoded_name(token)?;
        if name.contains(['{', '}']) {
            return Ok(());
        }
        let defs = &mut self.definitions;
        let mut found = false;
        if let Some(targets) = defs.names.get(name.as_ref()) {
            for &target in targets {
                self.control.check()?;
                if compatible(&defs.branch, &defs.nodes[target].branch, self.ledger)? {
                    found = true;
                    if let Some(owner) = defs.owner {
                        push(
                            &mut defs.nodes[owner].edges,
                            (target, token.span),
                            self.ledger,
                        )?;
                    }
                }
            }
        }
        if !found {
            for pattern in &defs.dynamic {
                self.control.check()?;
                self.ledger.charge_work(1)?;
                let first = pattern
                    .find(['{', '}'])
                    .expect("interpolated definition name");
                let last = pattern
                    .rfind(['{', '}'])
                    .expect("interpolated definition name");
                if name.starts_with(&pattern[..first]) && name.ends_with(&pattern[last + 1..]) {
                    return Ok(());
                }
            }
            self.error(
                "bzi.unknown_definition",
                token.span,
                "unknown Recipe definition",
            )?;
        }
        Ok(())
    }

    pub(super) fn definition_cycles(&mut self) -> Result<(), TextError> {
        let defs = &self.definitions.nodes;
        self.ledger.charge_buffer(defs.len(), size_of::<u8>())?;
        let mut colors = vec![0u8; defs.len()];
        let mut stack = Vec::new();
        for root in 0..defs.len() {
            if colors[root] == 2 {
                continue;
            }
            colors[root] = 1;
            push(&mut stack, (root, 0, true), self.ledger)?;
            while let Some((id, next, complete)) = stack.last_mut() {
                let node = &defs[*id];
                self.control.check()?;
                self.ledger
                    .charge_work(1)
                    .map_err(|error| TextError::at(error, node.span))?;
                let Some(&(target, span)) = node.edges.get(*next) else {
                    // An edge excluded by an ancestor branch can be available from another root.
                    colors[*id] = if *complete { 2 } else { 0 };
                    let (_, _, complete) = stack.pop().expect("active definition");
                    if let Some((_, _, parent_complete)) = stack.last_mut() {
                        *parent_complete &= complete;
                    }
                    continue;
                };
                *next += 1;
                match colors[target] {
                    1 => {
                        return self.error(
                            "bzi.definition_cycle",
                            span,
                            "cyclic Recipe definition reference",
                        );
                    }
                    2 => continue,
                    _ => {}
                }
                let branch = &defs[target].branch;
                let mut allowed = true;
                if !branch.is_empty() {
                    for &(ancestor, _, _) in &stack {
                        if !compatible(branch, &defs[ancestor].branch, self.ledger)? {
                            allowed = false;
                            break;
                        }
                    }
                }
                if allowed {
                    colors[target] = 1;
                    push(&mut stack, (target, 0, true), self.ledger)?;
                } else {
                    stack.last_mut().expect("active definition").2 = false;
                }
            }
        }
        self.ledger
            .release_memory(stack.capacity() * size_of::<(usize, usize, bool)>() + colors.len());
        Ok(())
    }
}

fn compatible(
    left: &[Branch],
    right: &[Branch],
    ledger: &mut ModelLedger,
) -> Result<bool, TextError> {
    ledger.charge_work(1 + left.len() + right.len())?;
    let mut right = right.iter().peekable();
    for &(site, yes) in left {
        while right.next_if(|&&(other, _)| other < site).is_some() {}
        if right
            .peek()
            .is_some_and(|&&(other, alternative)| other == site && alternative != yes)
        {
            return Ok(false);
        }
    }
    Ok(true)
}
