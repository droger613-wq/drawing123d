//! 一個剖面的全部折線變成草圖圖元：面板與 CLI 共用。

use crate::section_cut::SectionChain;
use crate::section_fit::{fit_section, fit_section_spline};
use geom::sketch::new_entity_id;
use geom::SketchEntity;

/// 短於「容差 × 此倍數」的折線當碎屑，不擬合。
const MIN_LENGTH_FACTOR: f64 = 5.0;

/// 一次擬合的結果。
#[derive(Clone, Debug, Default)]
pub struct ChainsFit {
    pub entities: Vec<SketchEntity>,
    /// 取樣點到圖元的最大誤差（mm）。
    pub max: f64,
    /// 擬合失敗、沒放進草圖的折線數。
    pub failed: usize,
    /// 太短而略過的折線數。
    pub dropped: usize,
}

/// 逐條擬合；`spline` 時尖角之間的曲線用樣條。圖元編號在整批內不重複。
pub fn fit_chains(chains: &[SectionChain], tolerance: f64, spline: bool) -> ChainsFit {
    let mut seq = 0;
    let mut out = ChainsFit::default();
    for chain in chains {
        if chain.length() < MIN_LENGTH_FACTOR * tolerance {
            out.dropped += 1;
            continue;
        }
        let mut next = || new_entity_id(&mut seq);
        let fit = if spline {
            fit_section_spline(chain, tolerance, &mut next)
        } else {
            fit_section(chain, tolerance, &mut next)
        };
        match fit {
            Ok(fit) => {
                out.max = out.max.max(fit.max);
                out.entities.extend(fit.entities);
            }
            Err(_) => out.failed += 1,
        }
    }
    out
}

/// 折線圍出的面積（不分方向）。
fn area(chain: &SectionChain) -> f64 {
    let p = &chain.points;
    let twice: f64 = (0..p.len()).map(|i| (p[i], p[(i + 1) % p.len()])).map(|(a, b)| a[0] * b[1] - b[0] * a[1]).sum();
    twice.abs() * 0.5
}

/// 面積最大的封閉折線（放樣只取外輪廓）。
pub fn outer_chain(chains: &[SectionChain]) -> Option<&SectionChain> {
    chains.iter().filter(|c| c.closed).max_by(|a, b| area(a).total_cmp(&area(b)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(size: f64, closed: bool) -> SectionChain {
        SectionChain { points: vec![[0.0, 0.0], [size, 0.0], [size, size], [0.0, size]], closed }
    }

    #[test]
    fn crumbs_are_dropped_and_ids_are_unique() {
        let fit = fit_chains(&[square(10.0, true), square(20.0, true), square(0.01, true)], 0.05, false);
        assert_eq!((fit.entities.len(), fit.dropped, fit.failed), (8, 1, 0));
        let ids: std::collections::HashSet<_> = fit.entities.iter().map(geom::sketch::entity_id).collect();
        assert_eq!(ids.len(), 8);
    }

    #[test]
    fn the_outer_chain_is_the_largest_closed_one() {
        let chains = [square(5.0, true), square(50.0, false), square(10.0, true)];
        assert_eq!(outer_chain(&chains), Some(&chains[2]));
        assert_eq!(outer_chain(&chains[1..2]), None);
    }
}
