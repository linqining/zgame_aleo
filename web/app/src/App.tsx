import { useMemo, useState } from 'react';

import {
  ZgameAleoApi,
  type AleoProvingStatus,
  type AleoSession,
  type AleoTable,
} from './api';
import { initializeProtocolPlayer } from './protocol';
import { connectedAddress, transactionIdFromWalletResult, walletOptions } from './wallet';

const api = new ZgameAleoApi(import.meta.env.VITE_ZGAME_ALEO_API ?? 'http://127.0.0.1:9011');

export function App() {
  const wallets = useMemo(walletOptions, []);
  const [walletId, setWalletId] = useState(wallets.find((wallet) => wallet.installed)?.id ?? '');
  const [session, setSession] = useState<AleoSession>();
  const [protocolKey, setProtocolKey] = useState('');
  const [proving, setProving] = useState<AleoProvingStatus>();
  const [table, setTable] = useState<AleoTable>();
  const [tableId, setTableId] = useState('');
  const [players, setPlayers] = useState('mock:alice, mock:bob, mock:carol');
  const [amount, setAmount] = useState(10);
  const [status, setStatus] = useState('等待连接 Aleo 钱包');
  const [busy, setBusy] = useState(false);

  async function connect() {
    const selected = wallets.find((wallet) => wallet.id === walletId);
    if (!selected) throw new Error('请选择 Aleo 钱包');
    if (!selected.installed) throw new Error(`${selected.name} 尚未安装`);
    setBusy(true);
    setStatus('正在连接钱包…');
    try {
      const address = connectedAddress(await selected.wallet.connect());
      setStatus('正在签署一次性登录挑战…');
      const nextSession = await api.authenticate(selected.wallet, address);
      await api.currentSession(nextSession);
      setStatus('正在初始化 Aleo 原生 WASM…');
      const protocol = await initializeProtocolPlayer(selected.wallet, address);
      const provingStatus = await api.provingStatus(nextSession);
      setSession(nextSession);
      setProtocolKey(protocol.publicKeyHex);
      setProving(provingStatus);
      setStatus('钱包、会话与 WASM 已就绪');
    } catch (error) {
      setStatus(error instanceof Error ? error.message : String(error));
      throw error;
    } finally {
      setBusy(false);
    }
  }

  function selectedWallet() {
    const selected = wallets.find((wallet) => wallet.id === walletId);
    if (!selected) throw new Error('请选择 Aleo 钱包');
    return selected.wallet;
  }

  async function createTable() {
    if (!session) throw new Error('请先连接钱包');
    setBusy(true);
    setStatus('正在创建 Aleo 原生牌桌…');
    try {
      const next = await api.createTable(
        session,
        players.split(',').map((value) => value.trim()).filter(Boolean),
      );
      setTable(next);
      setTableId(next.id);
      if (next.creation_call) {
        setStatus('请在钱包确认 Aleo 牌桌创建交易…');
        const transactionId = transactionIdFromWalletResult(await selectedWallet().execute({
          program: next.creation_call.program,
          function: next.creation_call.function,
          inputs: next.creation_call.inputs,
        }));
        const submitted = await api.submitTableCreation(session, next.id, transactionId);
        setTable(submitted.table);
        setStatus(`牌桌创建交易已广播 ${transactionId.slice(0, 14)}…，等待 Testnet 确认`);
        void trackTableCreation(session, next.id);
      } else {
        setStatus('牌桌已创建，可以由当前行动钱包签署动作');
      }
    } catch (error) {
      setStatus(error instanceof Error ? error.message : String(error));
    } finally {
      setBusy(false);
    }
  }

  async function trackTableCreation(activeSession: AleoSession, activeTableId: string) {
    for (let attempt = 0; attempt < 900; attempt += 1) {
      try {
        const creation = await api.tableCreation(activeSession, activeTableId);
        setTable(creation.table);
        if (creation.status === 'confirmed') {
          setStatus(
            `Aleo 牌桌已确认${creation.block_height ? `（区块 ${creation.block_height}）` : ''}，可以开始游戏`,
          );
          return;
        }
      } catch (error) {
        setStatus(error instanceof Error ? error.message : String(error));
        return;
      }
      await new Promise((resolve) => window.setTimeout(resolve, 1_000));
    }
    setStatus('牌桌创建仍在 Testnet 确认中，可稍后刷新');
  }

  async function loadTable() {
    if (!session || !tableId) return;
    setBusy(true);
    try {
      const next = await api.table(session, tableId);
      setTable(next);
      setStatus('牌桌状态已刷新');
    } catch (error) {
      setStatus(error instanceof Error ? error.message : String(error));
    } finally {
      setBusy(false);
    }
  }

  async function play(kind: 'check' | 'call' | 'fold' | 'bet' | 'raise') {
    if (!session || !table) return;
    setBusy(true);
    setStatus(`正在预览并签署 ${kind} 动作…`);
    try {
      const result = await api.submitAction(
        session,
        selectedWallet(),
        table.id,
        kind,
        kind === 'bet' || kind === 'raise' ? amount : undefined,
      );
      setTable(result.table);
      setStatus(`动作已进入 Aleo job ${result.job_id.slice(0, 12)}…（${result.status}）`);
      void trackJob(
        session,
        table.id,
        result.job_id,
        result.table.chain_status === 'mock',
      );
    } catch (error) {
      setStatus(error instanceof Error ? error.message : String(error));
    } finally {
      setBusy(false);
    }
  }

  async function trackJob(
    activeSession: AleoSession,
    activeTableId: string,
    initialJobId: string,
    mockFinality: boolean,
  ) {
    const labels: Record<string, string> = {
      accepted: '等待后端证明',
      proving: '后端正在生成 Varuna 证明',
      proved: '证明完成，正在生成 Aleo 交易',
      prepared: '交易已持久化，正在广播',
      submitted: '交易已广播，等待 Testnet 确认',
      finalized: mockFinality ? '本地模拟已完成' : 'Testnet 已确认',
      retryablefailure: '证明暂时失败，正在重试',
      permanentfailure: '动作证明永久失败',
    };
    const seen = new Set<string>();
    let jobId = initialJobId;
    while (!seen.has(jobId)) {
      seen.add(jobId);
      let finalized = false;
      for (let attempt = 0; attempt < 900; attempt += 1) {
        try {
          const job = await api.job(activeSession, jobId);
          const suffix = job.transaction_id ? ` · ${job.transaction_id.slice(0, 14)}…` : '';
          setStatus(`${labels[job.status] ?? job.status}${suffix}`);
          if (job.status === 'finalized') {
            setStatus(
              mockFinality
                ? '本地模拟已完成'
                : `Testnet 已确认${job.finalized_block_height ? `（区块 ${job.finalized_block_height}）` : ''}${suffix}`,
            );
            finalized = true;
            break;
          }
          if (job.status === 'permanentfailure') {
            setStatus(job.error ?? '动作证明永久失败');
            return;
          }
        } catch (error) {
          setStatus(error instanceof Error ? error.message : String(error));
          return;
        }
        await new Promise((resolve) => window.setTimeout(resolve, 1_000));
      }
      if (!finalized) {
        setStatus(`Aleo job ${jobId.slice(0, 12)}… 仍在后台处理，可稍后刷新`);
        return;
      }

      // A round-closing action can enqueue RevealComplete/ShowdownReady, and
      // confirmed Ready/Terminal jobs enqueue the next confirmed-only step.
      // Refresh the authoritative zgame_aleo table and continue following that
      // chain instead of stopping at the player's first finalized transaction.
      try {
        let nextTable = await api.table(activeSession, activeTableId);
        // Reconciliation marks a job finalized immediately before the worker
        // admits a confirmed-only Terminal/NextHand follow-up. If the browser
        // lands in that small interval, keep refreshing only for phases that
        // are defined to require another coordinator job.
        for (let attempt = 0; attempt < 20; attempt += 1) {
          const waitingForConfirmedFollowup = nextTable.phase === 'ready' || nextTable.phase === 'terminal';
          if (!waitingForConfirmedFollowup || (nextTable.last_job && nextTable.last_job !== jobId)) {
            break;
          }
          await new Promise((resolve) => window.setTimeout(resolve, 250));
          nextTable = await api.table(activeSession, activeTableId);
        }
        setTable(nextTable);
        if (!nextTable.last_job || nextTable.last_job === jobId || seen.has(nextTable.last_job)) return;
        jobId = nextTable.last_job;
        setStatus(`继续跟踪 Aleo 流程 ${jobId.slice(0, 12)}…`);
      } catch (error) {
        setStatus(error instanceof Error ? error.message : String(error));
        return;
      }
    }
  }

  return (
    <main>
      <section className="hero">
        <p className="eyebrow">ALEO TESTNET · NATIVE VARUNA</p>
        <h1>ZGame Aleo</h1>
        <p className="lede">
          纯 Aleo 扑克运行入口。钱包负责身份和链上执行，浏览器 WASM 生成
          BLS12-377 私有协议证明，服务端验证后进入 coordinator。
        </p>
      </section>
      <section className="panel">
        <label htmlFor="wallet">Aleo 钱包</label>
        <select id="wallet" value={walletId} onChange={(event) => setWalletId(event.target.value)}>
          <option value="">请选择</option>
          {wallets.map((wallet) => (
            <option key={wallet.id} value={wallet.id} disabled={!wallet.installed}>
              {wallet.name}{wallet.installed ? '' : '（未安装）'}
            </option>
          ))}
        </select>
        <button type="button" disabled={busy || !walletId} onClick={() => void connect()}>
          {busy ? '处理中…' : '连接并初始化'}
        </button>
        <p className="status" data-ready={Boolean(session)}>{status}</p>
        {session && (
          <dl>
            <div><dt>钱包地址</dt><dd>{session.address}</dd></div>
            <div><dt>协议公钥</dt><dd>{protocolKey}</dd></div>
            <div><dt>会话到期</dt><dd>{new Date(session.expiresAt * 1000).toLocaleString()}</dd></div>
            <div>
              <dt>证明服务</dt>
              <dd>
                {proving?.enabled
                  ? `${proving.workers.length} 个证明 worker；${proving.submission ? `提交器 ${proving.submission.state}` : '未配置链上提交器'}`
                  : '本地未配置 deployment worker'}
              </dd>
            </div>
          </dl>
        )}
      </section>
      {session && (
        <section className="panel game-panel">
          <h2>Aleo 原生牌桌</h2>
          <label htmlFor="players">三位玩家地址（逗号分隔）</label>
          <input
            id="players"
            value={players}
            onChange={(event) => setPlayers(event.target.value)}
          />
          <button type="button" disabled={busy} onClick={() => void createTable()}>
            创建牌桌
          </button>
          <div className="table-loader">
            <label htmlFor="table-id">牌桌 ID</label>
            <input
              id="table-id"
              value={tableId}
              onChange={(event) => setTableId(event.target.value)}
            />
            <button type="button" disabled={busy || !tableId} onClick={() => void loadTable()}>
              刷新状态
            </button>
          </div>
          {table && (
            <div className="table-state">
              <div className="table-summary">
                <span>链上 {table.chain_status}</span>
                <span>阶段 {table.phase}</span>
                <span>手牌 {table.hand_id}</span>
                <span>序号 {table.call_seq}</span>
                <span>街道 {table.street}</span>
                <span>底池 {table.pot}</span>
                <span>当前下注 {table.current_bet}</span>
              </div>
              <p>
                当前行动：<code>{table.current_turn ?? '等待 permissionless transition'}</code>
              </p>
              <div className="seats">
                {table.seats.map((seat) => (
                  <article key={seat.seat} data-turn={seat.address === table.current_turn}>
                    <strong>Seat {seat.seat}</strong>
                    <code>{seat.address}</code>
                    <span>筹码 {seat.stack}</span>
                    <span>下注 {seat.bet}</span>
                    {seat.folded && <span>已弃牌</span>}
                    {seat.all_in && <span>All-in</span>}
                  </article>
                ))}
              </div>
              <div className="actions">
                <label htmlFor="amount">Bet / Raise 数额</label>
                <input
                  id="amount"
                  type="number"
                  min={1}
                  value={amount}
                  onChange={(event) => setAmount(Number(event.target.value))}
                />
                {table.available_actions.map((action) => (
                  <button
                    key={action}
                    type="button"
                    disabled={
                      busy
                      || table.current_turn !== session.address
                      || (table.chain_status !== 'confirmed' && table.chain_status !== 'mock')
                    }
                    onClick={() => void play(action)}
                  >
                    {action.toUpperCase()}
                  </button>
                ))}
              </div>
            </div>
          )}
        </section>
      )}
    </main>
  );
}
