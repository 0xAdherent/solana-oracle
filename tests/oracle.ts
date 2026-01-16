import * as anchor from "@coral-xyz/anchor";
import { Program } from "@coral-xyz/anchor";
import { Oracle } from "../target/types/oracle"; // 自动生成的类型
import { PublicKey, SystemProgram } from "@solana/web3.js";
import { assert } from "chai";

describe("oracle", () => {
  const provider = anchor.AnchorProvider.env();
  anchor.setProvider(provider);

  const program = anchor.workspace.Oracle as Program<Oracle>;

  const owner = provider.wallet;
  const feeder1 = anchor.web3.Keypair.generate();
  const feeder2 = anchor.web3.Keypair.generate();

  const CONFIG_SEED = Buffer.from("config");
  const PRICE_SEED = Buffer.from("price");

  let configPda: PublicKey;
  let bumpConfig: number;

  // Helper: derive price PDA
  const getPricePda = (tid: number): [PublicKey, number] => {
    return anchor.web3.PublicKey.findProgramAddressSync(
      [PRICE_SEED, Buffer.from([tid])],
      program.programId
    );
  };

  before(async () => {
    // Fund feeders
    await provider.connection.confirmTransaction(
      await provider.connection.requestAirdrop(feeder1.publicKey, 1e9),
      "confirmed"
    );
    await provider.connection.confirmTransaction(
      await provider.connection.requestAirdrop(feeder2.publicKey, 1e9),
      "confirmed"
    );

    // Derive config PDA
    [configPda, bumpConfig] = anchor.web3.PublicKey.findProgramAddressSync(
      [CONFIG_SEED],
      program.programId
    );
  });

  it("Initialize config", async () => {
    await program.methods
      .initialize(new anchor.BN(300)) // 5-minute update interval
      .accounts({
        owner: owner.publicKey,
        config: configPda,
        systemProgram: SystemProgram.programId,
      })
      .rpc();

    const config = await program.account.config.fetch(configPda);
    assert.equal(config.owner.toBase58(), owner.publicKey.toBase58());
    assert.equal(config.updateInterval.toNumber(), 300);
    assert.lengthOf(config.feeders, 0);
  });

  it("Set feeder", async () => {
    await program.methods
      .setFeeder(feeder1.publicKey, true)
      .accounts({
        owner: owner.publicKey,
        config: configPda,
      })
      .signers([])
      .rpc();

    const config = await program.account.config.fetch(configPda);
    assert.isTrue(
      config.feeders.some((f) => f.equals(feeder1.publicKey)),
      "feeder1 should be added"
    );
  });

  it("Register token price (tid=1)", async () => {
    const tid = 1;
    const [pricePda] = getPricePda(tid);

    await program.methods
      .registerTokenPrice(tid, new anchor.BN(123456), 6) // price = 123456, decimal = 6
      .accounts({
        owner: owner.publicKey,
        config: configPda,
        priceInfo: pricePda,
        systemProgram: SystemProgram.programId,
      })
      .rpc();

    const priceInfo = await program.account.priceInfo.fetch(pricePda);
    assert.equal(priceInfo.tid, tid);
    assert.equal(priceInfo.price.toNumber(), 123456);
    assert.equal(priceInfo.decimal, 6);
    assert.isAbove(priceInfo.timestamp.toNumber(), 0);
  });

  it("Update token price (single)", async () => {
    const tid = 1;
    const [pricePda] = getPricePda(tid);
    const newPrice = new anchor.BN(124000);
    const now = Math.floor(Date.now() / 1000);

    await program.methods
      .updateTokenPrice(tid, newPrice, new anchor.BN(now))
      .accounts({
        config: configPda,
        feeder: feeder1.publicKey,
        priceInfo: pricePda,
      })
      .signers([feeder1])
      .rpc();

    const priceInfo = await program.account.priceInfo.fetch(pricePda);
    assert.equal(priceInfo.price.toNumber(), 124000);
    assert.equal(priceInfo.timestamp.toNumber(), now);
  });

  it("Update token price batch", async () => {
    // Register tid=2
    const tid2 = 2;
    const [pricePda2] = getPricePda(tid2);
    await program.methods
      .registerTokenPrice(tid2, new anchor.BN(98765), 8)
      .accounts({
        owner: owner.publicKey,
        config: configPda,
        priceInfo: pricePda2,
        systemProgram: SystemProgram.programId,
      })
      .rpc();

    const tids = [1, 2];
    const prices = [new anchor.BN(125000), new anchor.BN(99000)];
    const timestamps = [
      new anchor.BN(Math.floor(Date.now() / 1000)),
      new anchor.BN(Math.floor(Date.now() / 1000)),
    ];

    const priceAccounts = tids.map((tid) => getPricePda(tid)[0]);

    await program.methods
      .updateTokenPriceBatch(tids, prices, timestamps)
      .accounts({
        config: configPda,
        feeder: feeder1.publicKey,
      })
      .remainingAccounts(
        priceAccounts.map((pubkey) => ({
          pubkey,
          isWritable: true,
          isSigner: false,
        }))
      )
      .signers([feeder1])
      .rpc();

    // Verify
    const info1 = await program.account.priceInfo.fetch(getPricePda(1)[0]);
    const info2 = await program.account.priceInfo.fetch(getPricePda(2)[0]);
    assert.equal(info1.price.toNumber(), 125000);
    assert.equal(info2.price.toNumber(), 99000);
  });

  it("Set new owner", async () => {
    const newOwner = anchor.web3.Keypair.generate();
    await provider.connection.confirmTransaction(
      await provider.connection.requestAirdrop(newOwner.publicKey, 1e9),
      "confirmed"
    );

    await program.methods
      .setOwner(newOwner.publicKey)
      .accounts({
        owner: owner.publicKey,
        config: configPda,
      })
      .rpc();

    const config = await program.account.config.fetch(configPda);
    assert.equal(config.owner.toBase58(), newOwner.publicKey.toBase58());
  });

  it("Non-owner cannot register token", async () => {
    const tid = 3;
    const [pricePda] = getPricePda(tid);

    try {
      await program.methods
        .registerTokenPrice(tid, new anchor.BN(100), 6)
        .accounts({
          owner: feeder1.publicKey, // not owner!
          config: configPda,
          priceInfo: pricePda,
          systemProgram: SystemProgram.programId,
        })
        .signers([feeder1])
        .rpc();
      assert.fail("Should have thrown");
    } catch (err) {
      assert.include(err.toString(), "NotOwner");
    }
  });
});
