use std::{collections::HashMap, ops::Range};

use baozi_import::{DecodeBudget, ImportContext, ImportError};

use crate::{fragment, invalid, push, reserve_map, xml::Element};

pub(super) struct Library<'a> {
    pub(super) channels: Vec<Element<'a>>,
    pub(super) clips: Vec<Clip<'a>>,
}

pub(super) struct Clip<'a> {
    pub(super) name: Option<&'a str>,
    pub(super) start: Option<f64>,
    pub(super) end: Option<f64>,
    pub(super) channels: Vec<Range<usize>>,
}

impl<'a> Library<'a> {
    pub(super) fn read(
        root: Element<'a>,
        budget: &DecodeBudget,
        ctx: &ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        let mut channels = Vec::new();
        let mut animations = HashMap::new();
        let mut stack = Vec::new();
        for library in root.children_named("library_animations") {
            push(&mut stack, (library, 0, library.children()), ctx)?;
            while let Some((element, start, children)) = stack.last_mut() {
                ctx.check_cancelled()?;
                match children.next() {
                    Some(child) if child.name() == "animation" => {
                        push(&mut stack, (child, channels.len(), child.children()), ctx)?;
                    }
                    Some(child) if child.name() == "channel" && element.name() == "animation" => {
                        push(&mut channels, child, ctx)?;
                    }
                    Some(_) => {}
                    None => {
                        if element.name() == "animation"
                            && let Some(id) = element.attr("id")
                        {
                            reserve_map(&mut animations, budget, "COLLADA animation IDs")?;
                            animations.insert(id, *start..channels.len());
                        }
                        stack.pop();
                    }
                }
            }
        }

        let mut clips = Vec::new();
        for library in root.children_named("library_animation_clips") {
            for element in library.children_named("animation_clip") {
                ctx.check_cancelled()?;
                let mut ranges = Vec::new();
                for instance in element.children_named("instance_animation") {
                    ctx.check_cancelled()?;
                    let url = instance
                        .attr("url")
                        .ok_or_else(|| invalid("instance_animation requires a URL"))?;
                    let id = fragment(url)?;
                    let range = animations.get(id).ok_or_else(|| {
                        invalid(format_args!(
                            "animation clip references unknown animation #{id}"
                        ))
                    })?;
                    if !range.is_empty() {
                        push(&mut ranges, range.clone(), ctx)?;
                    }
                }
                if ranges.is_empty() && element.child("instance_animation").is_none() {
                    return Err(invalid("animation_clip requires an instance_animation"));
                }
                merge(&mut ranges, ctx)?;
                let start = time(element, "start")?.unwrap_or(0.0);
                let end = time(element, "end")?;
                if let Some(end) = end {
                    duration(start, end)?;
                }
                push(
                    &mut clips,
                    Clip {
                        name: element.attr("name").or_else(|| element.attr("id")),
                        start: Some(start),
                        end,
                        channels: ranges,
                    },
                    ctx,
                )?;
            }
        }
        if clips.is_empty() && !channels.is_empty() {
            let mut ranges = budget.array(1, "COLLADA implicit animation clip range")?;
            ranges.push(0..channels.len());
            push(
                &mut clips,
                Clip {
                    name: None,
                    start: None,
                    end: None,
                    channels: ranges,
                },
                ctx,
            )?;
        }
        Ok(Self { channels, clips })
    }

    /// Visits each selected channel once even if authored clips overlap.
    pub(super) fn selected(
        &self,
        ctx: &ImportContext<'_>,
    ) -> Result<Vec<Range<usize>>, ImportError> {
        let mut ranges = Vec::new();
        for clip in &self.clips {
            for range in &clip.channels {
                push(&mut ranges, range.clone(), ctx)?;
            }
        }
        merge(&mut ranges, ctx)?;
        Ok(ranges)
    }
}

fn merge(ranges: &mut Vec<Range<usize>>, ctx: &ImportContext<'_>) -> Result<(), ImportError> {
    ranges.sort_unstable_by_key(|range| range.start);
    let mut count = 0;
    for read in 0..ranges.len() {
        ctx.check_cancelled()?;
        if count != 0 && ranges[read].start <= ranges[count - 1].end {
            ranges[count - 1].end = ranges[count - 1].end.max(ranges[read].end);
        } else {
            ranges[count] = ranges[read].clone();
            count += 1;
        }
    }
    ranges.truncate(count);
    Ok(())
}

fn time(element: Element<'_>, name: &str) -> Result<Option<f64>, ImportError> {
    element
        .attr(name)
        .map(|text| {
            text.trim()
                .parse::<f64>()
                .ok()
                .filter(|value| value.is_finite())
                .ok_or_else(|| invalid(format_args!("invalid animation clip {name} time")))
        })
        .transpose()
}

pub(super) fn duration(start: f64, end: f64) -> Result<f64, ImportError> {
    let duration = end - start;
    if duration.is_finite() && duration >= 0.0 {
        Ok(duration)
    } else {
        Err(invalid(
            "animation clip time range is reversed or cannot be represented",
        ))
    }
}
