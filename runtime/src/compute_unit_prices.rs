use solana_pubkey::Pubkey;

#[derive(Clone, Copy, Debug)]
pub struct PricePercentile(u16);

impl PricePercentile {
    pub const MAX: u16 = crate::inflation_rewards::MAX_BPS;

    pub fn new(basis_points: u16) -> Option<Self> {
        (basis_points <= Self::MAX).then_some(Self(basis_points))
    }

    fn pick<T>(self, sorted: &[T]) -> Option<&T> {
        let rank = sorted.len() * usize::from(self.0) / usize::from(Self::MAX);
        sorted.get(rank).or(sorted.last())
    }
}

#[derive(Debug, Default)]
pub struct ComputeUnitPrices {
    block: Vec<u64>,
    writable_accounts: Vec<(Pubkey, u64)>,
}

impl ComputeUnitPrices {
    pub fn push(&mut self, price: u64, writable_accounts: &[Pubkey]) {
        self.block.push(price);
        self.writable_accounts
            .extend(writable_accounts.iter().map(|account| (*account, price)));
    }

    pub fn sort(&mut self) {
        self.block.sort_unstable();
        self.block.shrink_to_fit();
        self.writable_accounts.sort_unstable();
        self.writable_accounts.shrink_to_fit();
    }

    pub fn percentile(&self, percentile: PricePercentile, accounts: &[Pubkey]) -> u64 {
        accounts
            .iter()
            .filter_map(|account| percentile.pick(self.account_entries(account)))
            .map(|(_, price)| price)
            .chain(percentile.pick(&self.block))
            .max()
            .copied()
            .unwrap_or_default()
    }

    fn account_entries(&self, account: &Pubkey) -> &[(Pubkey, u64)] {
        let start = self
            .writable_accounts
            .partition_point(|(key, _)| key < account);
        let entries = &self.writable_accounts[start..];
        &entries[..entries.partition_point(|(key, _)| key == account)]
    }
}
