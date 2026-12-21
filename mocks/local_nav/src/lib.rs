#![no_std]

use soroban_sdk::{contract, contractimpl, symbol_short, Address, Env};

// Standalone-only feed, denominated in seven-decimal units.
#[contract]
pub struct LocalNav;

#[contractimpl]
impl LocalNav {
    pub fn __constructor(env: Env, admin: Address, collateral: Address) {
        env.storage()
            .instance()
            .set(&symbol_short!("admin"), &admin);
        env.storage()
            .instance()
            .set(&symbol_short!("asset"), &collateral);
        env.storage()
            .instance()
            .set(&symbol_short!("price"), &10_000_000i128);
    }

    pub fn collateral(env: Env) -> Address {
        env.storage()
            .instance()
            .get(&symbol_short!("asset"))
            .unwrap()
    }

    pub fn get_price(env: Env) -> i128 {
        env.storage()
            .instance()
            .get(&symbol_short!("price"))
            .unwrap()
    }

    pub fn set_price(env: Env, price: i128) {
        let admin: Address = env
            .storage()
            .instance()
            .get(&symbol_short!("admin"))
            .unwrap();
        admin.require_auth();
        assert!(price > 0);
        env.storage()
            .instance()
            .set(&symbol_short!("price"), &price);
    }
}
