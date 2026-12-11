use kernel::SimRng;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Offer {
    pub seller_id: u64,
    pub good_id: u64,
    pub quantity: u32,
    pub ask_price: i64,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Bid {
    pub buyer_id: u64,
    pub good_id: u64,
    pub quantity: u32,
    pub max_price: i64,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct MatchedTrade {
    pub seller_id: u64,
    pub buyer_id: u64,
    pub good_id: u64,
    pub quantity: u32,
    pub cleared_price: i64,
}

#[derive(Debug, Default)]
pub struct GoodsMarket {
    pub offers: Vec<Offer>,
    pub bids: Vec<Bid>,
}

#[derive(Debug)]
pub struct ClearResult {
    pub trades: Vec<MatchedTrade>,
    pub remaining_offers: Vec<Offer>,
    pub remaining_bids: Vec<Bid>,
}

impl GoodsMarket {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_offer(&mut self, offer: Offer) {
        self.offers.push(offer);
    }
    pub fn add_bid(&mut self, bid: Bid) {
        self.bids.push(bid);
    }

    /// Price-priority matching. Sellers sorted ask ASC, buyers by max_price DESC.
    /// Match while ask <= max_price. Cleared price = midpoint.
    pub fn clear(&mut self, _rng: &mut SimRng) -> ClearResult {
        // Drain and sort
        let mut offers: Vec<Offer> = self.offers.drain(..).collect();
        let mut bids: Vec<Bid> = self.bids.drain(..).collect();

        offers.sort_by_key(|o| o.ask_price);
        bids.sort_by_key(|b| std::cmp::Reverse(b.max_price));

        let mut offer_qty: Vec<u32> = offers.iter().map(|o| o.quantity).collect();
        let mut bid_qty: Vec<u32> = bids.iter().map(|b| b.quantity).collect();

        let mut trades = Vec::new();
        let mut offer_idx = 0;
        let mut bid_idx = 0;

        while offer_idx < offers.len() && bid_idx < bids.len() {
            let ask = offers[offer_idx].ask_price;
            let max = bids[bid_idx].max_price;
            if ask > max {
                break;
            }

            let cleared_price = (ask + max) / 2;
            let matched_qty = offer_qty[offer_idx].min(bid_qty[bid_idx]);

            trades.push(MatchedTrade {
                seller_id: offers[offer_idx].seller_id,
                buyer_id: bids[bid_idx].buyer_id,
                good_id: offers[offer_idx].good_id,
                quantity: matched_qty,
                cleared_price,
            });

            offer_qty[offer_idx] -= matched_qty;
            bid_qty[bid_idx] -= matched_qty;

            if offer_qty[offer_idx] == 0 {
                offer_idx += 1;
            }
            if bid_qty[bid_idx] == 0 {
                bid_idx += 1;
            }
        }

        // Collect remaining offers (from offer_idx onwards, plus any partially filled)
        let mut remaining_offers = Vec::new();
        for i in 0..offers.len() {
            if offer_qty[i] > 0 {
                let mut o = offers[i].clone();
                o.quantity = offer_qty[i];
                remaining_offers.push(o);
            }
        }
        let mut remaining_bids = Vec::new();
        for i in 0..bids.len() {
            if bid_qty[i] > 0 {
                let mut b = bids[i].clone();
                b.quantity = bid_qty[i];
                remaining_bids.push(b);
            }
        }

        ClearResult {
            trades,
            remaining_offers,
            remaining_bids,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernel::SimRng;

    #[test]
    fn full_clear() {
        let mut market = GoodsMarket::new();
        market.add_offer(Offer {
            seller_id: 1,
            good_id: 1,
            quantity: 10,
            ask_price: 100,
        });
        market.add_bid(Bid {
            buyer_id: 2,
            good_id: 1,
            quantity: 10,
            max_price: 120,
        });
        let mut rng = SimRng::new(1);
        let result = market.clear(&mut rng);
        assert_eq!(result.trades.len(), 1);
        assert_eq!(result.trades[0].quantity, 10);
        assert_eq!(result.trades[0].cleared_price, 110); // midpoint of 100 and 120
        assert!(result.remaining_offers.is_empty());
        assert!(result.remaining_bids.is_empty());
    }

    #[test]
    fn partial_clear() {
        let mut market = GoodsMarket::new();
        market.add_offer(Offer {
            seller_id: 1,
            good_id: 1,
            quantity: 10,
            ask_price: 100,
        });
        market.add_bid(Bid {
            buyer_id: 2,
            good_id: 1,
            quantity: 4,
            max_price: 150,
        });
        let mut rng = SimRng::new(1);
        let result = market.clear(&mut rng);
        assert_eq!(result.trades[0].quantity, 4);
        assert_eq!(result.remaining_offers[0].quantity, 6);
    }

    #[test]
    fn no_match() {
        let mut market = GoodsMarket::new();
        market.add_offer(Offer {
            seller_id: 1,
            good_id: 1,
            quantity: 5,
            ask_price: 200,
        });
        market.add_bid(Bid {
            buyer_id: 2,
            good_id: 1,
            quantity: 5,
            max_price: 100,
        });
        let mut rng = SimRng::new(1);
        let result = market.clear(&mut rng);
        assert!(result.trades.is_empty());
        assert_eq!(result.remaining_offers[0].quantity, 5);
        assert_eq!(result.remaining_bids[0].quantity, 5);
    }
}
