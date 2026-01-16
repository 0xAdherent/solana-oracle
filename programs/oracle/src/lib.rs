// lib.rs
use anchor_lang::prelude::*;

declare_id!("3rVTYgnpHpVpnhoC8BskD4LAup2Q1YJxBgub1aUWBumY"); 

const CONFIG_SEED: &[u8] = b"config";
const PRICE_SEED: &[u8] = b"price";

#[program]
pub mod oracle {
    use super::*;

    pub fn initialize(ctx: Context<Initialize>, update_interval: u64) -> Result<()> {
        let config = &mut ctx.accounts.config;
        config.owner = ctx.accounts.owner.key();
        config.update_interval = update_interval;
        config.feeders = vec![];
        Ok(())
    }

    pub fn set_owner(ctx: Context<SetOwner>, new_owner: Pubkey) -> Result<()> {
        require_neq!(new_owner, Pubkey::default(), OracleError::InvalidOwner);
        ctx.accounts.config.owner = new_owner;
        emit!(SetOwnerEvent {
            old_owner: ctx.accounts.owner.key(),
            new_owner,
        });
        Ok(())
    }

    pub fn set_feeder(ctx: Context<SetFeeder>, feeder: Pubkey, valid: bool) -> Result<()> {
        let config = &mut ctx.accounts.config;
        if valid {
            if !config.feeders.contains(&feeder) {
                config.feeders.push(feeder);
            }
        } else {
            config.feeders.retain(|&f| f != feeder);
        }
        emit!(SetFeederEvent {
            admin: ctx.accounts.owner.key(),
            feeder,
            valid,
        });
        Ok(())
    }

    pub fn set_update_interval(ctx: Context<SetUpdateInterval>, interval: u64) -> Result<()> {
        ctx.accounts.config.update_interval = interval;
        emit!(SetUpdateIntervalEvent {
            admin: ctx.accounts.owner.key(),
            interval,
        });
        Ok(())
    }

    pub fn register_token_price(
        ctx: Context<RegisterTokenPrice>,
        tid: u8,
        price: u64, // 注意：u64 足够表示常见价格（如 1e18 太大，建议用 u64 + scale）
        decimal: u8,
    ) -> Result<()> {
        require_gt!(price, 0, OracleError::InvalidPrice);

        let clock = Clock::get()?;
        let price_info = &mut ctx.accounts.price_info;
        price_info.tid = tid;
        price_info.price = price;
        price_info.decimal = decimal;
        price_info.timestamp = clock.unix_timestamp as u64;

        emit!(RegisterTokenPriceEvent {
            admin: ctx.accounts.owner.key(),
            tid,
            price,
            timestamp: price_info.timestamp,
        });
        Ok(())
    }

    pub fn update_token_price(
        ctx: Context<UpdateTokenPrice>,
        tid: u8,
        price: u64,
        timestamp: u64,
    ) -> Result<()> {
        require_gt!(price, 0, OracleError::InvalidPrice);
        require_eq!(ctx.accounts.price_info.tid, tid, OracleError::TidMismatch);

        let config = &ctx.accounts.config;
        require!(
            config.feeders.contains(&ctx.accounts.feeder.key()),
            OracleError::NotFeeder
        );

        let clock = Clock::get()?;
        let current_ts = clock.unix_timestamp as u64;
        require!(
            current_ts <= timestamp + config.update_interval,
            OracleError::StaleTimestamp
        );

        let price_info = &mut ctx.accounts.price_info;
        price_info.price = price;
        price_info.timestamp = timestamp;

        emit!(UpdateTokenPriceEvent {
            feeder: ctx.accounts.feeder.key(),
            tid,
            price,
            timestamp,
        });
        Ok(())
    }

    pub fn update_token_price_batch(
        ctx: Context<UpdateTokenPriceBatch>,
        tids: Vec<u16>,
        prices: Vec<u64>,
        timestamps: Vec<u64>,
    ) -> Result<()> {
        require!(!tids.is_empty(), OracleError::EmptyBatch);
        require_eq!(tids.len(), prices.len(), OracleError::BatchSizeMismatch);
        require_eq!(tids.len(), timestamps.len(), OracleError::BatchSizeMismatch);

        let config = &ctx.accounts.config;
        let feeder = ctx.accounts.feeder.key();
        require!(
            config.feeders.contains(&feeder),
            OracleError::NotFeeder
        );

        let clock = Clock::get()?;
        let current_ts = clock.unix_timestamp as u64;

        // 验证并更新每个 price account
        for i in 0..tids.len() {
            let tid = tids[i] as u8;
            let price = prices[i];
            let ts = timestamps[i];

            require_gt!(price, 0, OracleError::InvalidPrice);

            let price_account_info = ctx.remaining_accounts.get(i).ok_or(OracleError::InvalidAccount)?;
            require!(price_account_info.owner == ctx.program_id, OracleError::InvalidAccount);

            // 一次性可变借用
            let mut data_mut = price_account_info.try_borrow_mut_data()?;

            // 从可变引用中读取现有 tid（安全！）
            let existing_tid = data_mut[8];
            require_eq!(existing_tid, tid as u8, OracleError::TidMismatch);
            require!(
                current_ts <= ts + config.update_interval,
                OracleError::StaleTimestamp
            );

            // 直接修改
            data_mut[9..17].copy_from_slice(&price.to_le_bytes());
            data_mut[18..26].copy_from_slice(&ts.to_le_bytes());
        }

        emit!(UpdateTokenPriceBatchEvent {
            feeder,
            tids,
            prices,
            timestamps,
        });
        Ok(())
    }
}

// Accounts
#[derive(Accounts)]
pub struct Initialize<'info> {
    #[account(mut)]
    pub owner: Signer<'info>,
    #[account(
        init,
        seeds = [CONFIG_SEED],
        bump,
        payer = owner,
        space = 8 + 32 + 8 + (4 + 32 * 100) // max 100 feeders
    )]
    pub config: Account<'info, Config>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct SetOwner<'info> {
    #[account(mut, has_one = owner @ OracleError::NotOwner)]
    pub config: Account<'info, Config>,
    #[account(mut)]
    pub owner: Signer<'info>,
}

#[derive(Accounts)]
pub struct SetFeeder<'info> {
    #[account(mut, has_one = owner @ OracleError::NotOwner)]
    pub config: Account<'info, Config>,
    #[account(mut)]
    pub owner: Signer<'info>,
}

#[derive(Accounts)]
pub struct SetUpdateInterval<'info> {
    #[account(mut, has_one = owner @ OracleError::NotOwner)]
    pub config: Account<'info, Config>,
    #[account(mut)]
    pub owner: Signer<'info>,
}

#[derive(Accounts)]
#[instruction(tid: u8)]
pub struct RegisterTokenPrice<'info> {
    #[account(has_one = owner @ OracleError::NotOwner)]
    pub config: Account<'info, Config>,
    #[account(mut)]
    pub owner: Signer<'info>,
    #[account(
        init,
        seeds = [PRICE_SEED, &[tid]],
        bump,
        payer = owner,
        space = 8 + 1 + 8 + 1 + 8 // tid + price + decimal + timestamp
    )]
    pub price_info: Account<'info, PriceInfo>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
#[instruction(tid: u8)]
pub struct UpdateTokenPrice<'info> {
    pub config: Account<'info, Config>,
    #[account(mut)]
    pub feeder: Signer<'info>,
    #[account(
        mut,
        seeds = [PRICE_SEED, &[tid]],
        bump,
    )]
    pub price_info: Account<'info, PriceInfo>,
}

#[derive(Accounts)]
pub struct UpdateTokenPriceBatch<'info> {
    pub config: Account<'info, Config>,
    #[account(mut)]
    pub feeder: Signer<'info>,
    // price accounts passed via remaining_accounts
}

// State structs
#[account]
#[derive(Default)]
pub struct Config {
    pub owner: Pubkey,
    pub update_interval: u64,
    pub feeders: Vec<Pubkey>,
}

#[account]
#[derive(Default)]
pub struct PriceInfo {
    pub tid: u8,
    pub price: u64,
    pub decimal: u8,
    pub timestamp: u64,
}

// Events
#[event]
pub struct SetOwnerEvent {
    pub old_owner: Pubkey,
    pub new_owner: Pubkey,
}

#[event]
pub struct SetFeederEvent {
    pub admin: Pubkey,
    pub feeder: Pubkey,
    pub valid: bool,
}

#[event]
pub struct SetUpdateIntervalEvent {
    pub admin: Pubkey,
    pub interval: u64,
}

#[event]
pub struct RegisterTokenPriceEvent {
    pub admin: Pubkey,
    pub tid: u8,
    pub price: u64,
    pub timestamp: u64,
}

#[event]
pub struct UpdateTokenPriceEvent {
    pub feeder: Pubkey,
    pub tid: u8,
    pub price: u64,
    pub timestamp: u64,
}

#[event]
pub struct UpdateTokenPriceBatchEvent {
    pub feeder: Pubkey,
    pub tids: Vec<u16>,
    pub prices: Vec<u64>,
    pub timestamps: Vec<u64>,
}

// Custom errors
#[error_code]
pub enum OracleError {
    #[msg("Caller is not the owner")]
    NotOwner,
    #[msg("Invalid owner address")]
    InvalidOwner,
    #[msg("Caller is not a feeder")]
    NotFeeder,
    #[msg("Token already registered")]
    TokenAlreadyExists,
    #[msg("Token not registered")]
    TokenNotExists,
    #[msg("Invalid price")]
    InvalidPrice,
    #[msg("Timestamp too stale")]
    StaleTimestamp,
    #[msg("TID mismatch")]
    TidMismatch,
    #[msg("Batch size mismatch")]
    BatchSizeMismatch,
    #[msg("Empty batch")]
    EmptyBatch,
    #[msg("Invalid account provided")]
    InvalidAccount,
}
