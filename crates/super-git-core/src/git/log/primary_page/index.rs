//! The owner may retain only the immutable, bounded log bytes and offsets.
//! Neither this index nor its one-shot worker envelope is a checkout grant.
use super::*;

const ROWS: usize = 10_000;
const BYTES: usize = 4 * 1024 * 1024;

#[derive(PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Witness {
    grant: [u8; 32],
    manifest: [u8; 32],
}

fn binding(grant: &Primary) -> Result<[u8; 32]> {
    let mut hash = Sha256::new();
    hash.update(b"primary.index.grant.v1\0");
    hash.update(serde_json::to_vec(grant)?);
    Ok(hash.finalize().into())
}

fn manifest(files: &BTreeMap<PathBuf, Stamp>) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(b"primary.index.manifest.v1\0");
    for (path, entry) in files {
        let name = path.as_os_str().as_encoded_bytes();
        hash.update((name.len() as u64).to_be_bytes());
        hash.update(name);
        for field in [entry.dev, entry.ino, entry.size] {
            hash.update(field.to_be_bytes());
        }
        for pair in [entry.mtime, entry.ctime] {
            hash.update(pair.0.to_be_bytes());
            hash.update(pair.1.to_be_bytes());
        }
        hash.update([u8::from(entry.content.is_some())]);
        if let Some(content) = entry.content {
            hash.update(content);
        }
    }
    hash.finalize().into()
}

/// Reopen every source entry, with no Git process or private object copy.
pub fn observe(grant: &Primary) -> Result<Witness> {
    let deadline = Instant::now() + Duration::from_secs(20);
    verify(grant)?;
    let files = capture(&grant.path, None, deadline)?;
    let witness = Witness {
        grant: binding(grant)?,
        manifest: manifest(&files),
    };
    verify(grant)?;
    check(deadline)?;
    Ok(witness)
}

/// Private worker transport only. Neither profile nor renderer accepts a seed.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Seed {
    raw: String,
    source: Witness,
    checksum: [u8; 32],
}

fn checksum(raw: &str, source: &Witness) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(b"primary.index.rows.v1\0");
    hash.update(source.grant);
    hash.update(source.manifest);
    hash.update(raw.as_bytes());
    hash.finalize().into()
}

// Bound JSON expansion before allocating the private worker reply. This also
// leaves space for framing within the existing five MiB pipe limit.
struct Budget(usize);
impl Write for Budget {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0 = self
            .0
            .checked_sub(bytes.len())
            .ok_or_else(|| invalid(LIMIT))?;
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub fn build_index(grant: &Primary) -> Result<Seed> {
    verify(grant)?;
    let seed = with_private(
        &grant.path,
        &grant.head,
        &grant.refs,
        &grant.tags,
        |admin, files, deadline| {
            // Ask for one extra row. A prefix must never become an oldest page.
            let raw = git(
                admin,
                &[
                    "log",
                    "--topo-order",
                    "--no-show-signature",
                    "--no-notes",
                    "--no-color",
                    "--no-decorate",
                    "--no-patch",
                    "--no-ext-diff",
                    "--no-textconv",
                    "--encoding=UTF-8",
                    "-z",
                    LOG_FORMAT,
                    &format!("--max-count={}", ROWS + 1),
                    &grant.head,
                    "--",
                ],
                BYTES as u64,
                deadline,
            )?;
            let raw = String::from_utf8(raw).map_err(|_| invalid(UNAVAILABLE))?;
            offsets(&raw, &grant.head)?;
            let source = Witness {
                grant: binding(grant)?,
                manifest: manifest(files),
            };
            let seed = Seed {
                checksum: checksum(&raw, &source),
                source,
                raw,
            };
            serde_json::to_writer(Budget(BYTES), &seed).map_err(|_| invalid(LIMIT))?;
            Ok(seed)
        },
    )?;
    verify(grant)?;
    Ok(seed)
}

// Rows have nine NUL-terminated fields. Validate one record at a time,
// including the topology, before keeping only its end offset.
fn offsets(raw: &str, head: &str) -> io::Result<Box<[u32]>> {
    if raw.len() > BYTES {
        return Err(invalid(LIMIT));
    }
    let mut needed = HashSet::from([head]);
    let mut seen = HashSet::new();
    let mut ends = Vec::new();
    let mut start = 0;
    for (field, (end, _)) in raw.match_indices('\0').enumerate() {
        if (field + 1) % 9 != 0 {
            continue;
        }
        let record = &raw[start..=end];
        if ends.len() >= ROWS || record.len() > RECORD {
            return Err(invalid(LIMIT));
        }
        let mut fields = record.split('\0');
        let id = fields.next().ok_or_else(|| invalid(UNAVAILABLE))?;
        if !oid(id) || !needed.remove(id) || !seen.insert(id) {
            return Err(invalid(UNAVAILABLE));
        }
        let parents = fields.next().ok_or_else(|| invalid(UNAVAILABLE))?;
        for (n, parent) in parents.split_ascii_whitespace().enumerate() {
            if n >= PARENTS {
                return Err(invalid(LIMIT));
            }
            if !oid(parent) || seen.contains(parent) {
                return Err(invalid(UNAVAILABLE));
            }
            needed.insert(parent);
            // If even the unmatched parents cannot fit, stop before growing
            // either temporary set beyond the supported row count.
            if needed.len() + seen.len() > ROWS {
                return Err(invalid(LIMIT));
            }
        }
        parse_log(record.as_bytes())?;
        start = end + 1;
        ends.push(start as u32);
    }
    if start != raw.len() || ends.is_empty() || !needed.is_empty() {
        return Err(invalid(UNAVAILABLE));
    }
    if raw.len() + std::mem::size_of::<Index>() + ends.len() * std::mem::size_of::<u32>() > BYTES {
        return Err(invalid(LIMIT));
    }
    Ok(ends.into_boxed_slice())
}

impl Seed {
    pub fn bind(self, grant: &Primary) -> Result<Index> {
        if self.source.grant != binding(grant)?
            || self.checksum != checksum(&self.raw, &self.source)
        {
            return Err(invalid(UNAVAILABLE).into());
        }
        serde_json::to_writer(Budget(BYTES), &self).map_err(|_| invalid(LIMIT))?;
        let ends = offsets(&self.raw, &grant.head)?;
        Ok(Index {
            source: self.source,
            raw: self.raw.into_boxed_str(),
            ends,
        })
    }
}

// No Clone, Debug, wire or storage representation. Only decoded pages leave
// this owner, bracketed by two new observations from trusted native code.
pub struct Index {
    source: Witness,
    raw: Box<str>,
    ends: Box<[u32]>,
}

impl Index {
    pub fn len(&self) -> usize {
        self.ends.len()
    }
    pub fn is_empty(&self) -> bool {
        self.ends.is_empty()
    }
    pub fn retained_bytes(&self) -> usize {
        std::mem::size_of::<Self>() + self.raw.len() + std::mem::size_of_val(&*self.ends)
    }
    pub fn page(&self, grant: &Primary, offset: usize, oldest: bool) -> Result<Page> {
        self.with_proofs(grant, offset, oldest, || observe(grant))
    }

    /// The desktop host uses a fresh isolated worker for each observation.
    /// Errors invalidate the session. Never pass the source witness to the renderer.
    pub fn with_proofs(
        &self,
        grant: &Primary,
        offset: usize,
        oldest: bool,
        mut observe_now: impl FnMut() -> Result<Witness>,
    ) -> Result<Page> {
        if offset >= self.len()
            || !offset.is_multiple_of(PAGE_SIZE)
            || (oldest && offset != 0)
            || binding(grant)? != self.source.grant
            || observe_now()? != self.source
        {
            return Err(invalid(UNAVAILABLE).into());
        }
        let offset = if oldest {
            (self.len() - 1) / PAGE_SIZE * PAGE_SIZE
        } else {
            offset
        };
        let start = if offset == 0 {
            0
        } else {
            self.ends[offset - 1] as usize
        };
        let end = self.ends[(offset + PAGE_SIZE).min(self.len() - 1)] as usize;
        let mut commits = parse_log(&self.raw.as_bytes()[start..end])?;
        let (next, next_sha, next_parents) = if commits.len() > PAGE_SIZE {
            let seam = commits.remove(PAGE_SIZE);
            (Some(offset + PAGE_SIZE), Some(seam.sha), Some(seam.parents))
        } else {
            (None, None, None)
        };
        let result = Page {
            offset,
            total: oldest.then_some(self.len()),
            commits,
            next,
            next_sha,
            next_parents,
        };
        serde_json::to_writer(Budget(BYTES), &result).map_err(|_| invalid(LIMIT))?;
        if observe_now()? != self.source {
            return Err(invalid(UNAVAILABLE).into());
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(n: usize, parent: &str) -> String {
        format!("{n:040x}\0{parent}\0a\0c\0t\0u\0d\x00123\0subject\0")
    }
    #[test]
    fn truncated_disconnected_cyclic_and_oversize_rows_fail() {
        let head = format!("{:040x}", 1);
        let next = format!("{:040x}", 2);
        let first = row(1, &next);
        let last = row(2, "");
        assert_eq!(offsets(&(first.clone() + &last), &head).unwrap().len(), 2);
        for raw in [
            String::new(),
            first.clone(),
            row(1, &head),
            row(1, "") + &last,
            first.clone() + &row(2, &head),
            first.clone() + &last + &last,
            first + &last + "extra",
        ] {
            assert!(offsets(&raw, &head).is_err());
        }
        let parents = (2..=PARENTS + 2)
            .map(|n| format!("{n:040x}"))
            .collect::<Vec<_>>()
            .join(" ");
        assert!(offsets(&row(1, &parents), &head).is_err());
        let huge = row(1, "").replace("subject", &"x".repeat(RECORD));
        assert!(offsets(&huge, &head).is_err());
        assert!(check_page_records(huge.as_bytes()).is_err());
        assert!(check_page_records(row(1, &parents).as_bytes()).is_err());
        assert!(check_page_records(row(1, "").as_bytes()).is_ok());
        assert!(serde_json::to_writer(Budget(BYTES), &"\0".repeat(BYTES / 4)).is_err());
    }
}
