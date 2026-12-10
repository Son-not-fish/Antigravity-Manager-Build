import { useEffect, useMemo, useState } from 'react';
import {
    AlertCircle,
    ArrowUpRight,
    Check,
    CheckCircle2,
    Copy,
    RefreshCw,
    Search,
    ShieldCheck,
    Upload,
    X,
} from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { checkAntigravityAccess } from '../../services/accountService';
import type {
    Account,
    AntigravityAccessCheckResult,
    AntigravityAccessProgressEvent,
} from '../../types/account';
import { copyToClipboard } from '../../utils/clipboard';
import { cn } from '../../utils/cn';
import { isTauri } from '../../utils/env';
import { showToast } from '../common/ToastContainer';
import AntigravityAccessBadge from './AntigravityAccessBadge';

interface AntigravityAccessModalProps {
    isOpen: boolean;
    accounts: Account[];
    selectedIds: Set<string>;
    onClose: () => void;
    onRefreshAccounts: () => Promise<void>;
    onSelectAccountIds?: (ids: string[]) => void;
    onUploadEligibleToSupplier?: (eligibleIds: string[]) => void;
}

type ResultFilterType =
    | 'all'
    | 'eligible'
    | 'ineligible_all'
    | 'restricted'
    | 'validation'
    | 'banned'
    | 'token_invalid'
    | 'unknown';

export function AntigravityAccessModal({
    isOpen,
    accounts,
    selectedIds,
    onClose,
    onRefreshAccounts,
    onSelectAccountIds,
    onUploadEligibleToSupplier,
}: AntigravityAccessModalProps) {
    const { t } = useTranslation();

    const [scopeMode, setScopeMode] = useState<'all' | 'selected'>('all');
    const [deepProbe, setDeepProbe] = useState(true);
    const [autoOnboard, setAutoOnboard] = useState(false);

    const [isRunning, setIsRunning] = useState(false);
    const [progress, setProgress] = useState<AntigravityAccessProgressEvent | null>(null);
    const [checkResult, setCheckResult] = useState<AntigravityAccessCheckResult | null>(null);

    const [resultFilter, setResultFilter] = useState<ResultFilterType>('all');
    const [searchText, setSearchText] = useState('');

    useEffect(() => {
        if (!isOpen) return;
        setScopeMode(selectedIds.size > 0 ? 'selected' : 'all');
        setResultFilter('all');
        setSearchText('');
    }, [isOpen, selectedIds.size]);

    useEffect(() => {
        if (!isOpen || !isTauri()) return;
        let disposed = false;
        const unlistenPromise = import('@tauri-apps/api/event').then(({ listen }) =>
            listen<AntigravityAccessProgressEvent>('accounts://access-check-progress', (event) => {
                if (disposed) return;
                setProgress(event.payload);
            })
        );
        return () => {
            disposed = true;
            void unlistenPromise.then((fn) => fn()).catch(() => {});
        };
    }, [isOpen]);

    const targetAccounts = useMemo(() => {
        if (scopeMode === 'selected' && selectedIds.size > 0) {
            return accounts.filter((a) => selectedIds.has(a.id));
        }
        return accounts;
    }, [accounts, scopeMode, selectedIds]);

    const preOverview = useMemo(() => {
        let eligible = 0;
        let ineligible = 0;
        let unchecked = 0;
        for (const acc of targetAccounts) {
            if (!acc.antigravity_access) {
                unchecked += 1;
            } else if (acc.antigravity_access.eligible) {
                eligible += 1;
            } else if (acc.antigravity_access.status === 'unknown') {
                unchecked += 1;
            } else {
                ineligible += 1;
            }
        }
        return {
            total: targetAccounts.length,
            eligible,
            ineligible,
            unchecked,
        };
    }, [targetAccounts]);

    const handleStartCheck = async () => {
        if (isRunning || targetAccounts.length === 0) return;
        setIsRunning(true);
        setProgress(null);
        try {
            const accountIds =
                scopeMode === 'selected' && selectedIds.size > 0
                    ? Array.from(selectedIds)
                    : undefined;
            const res = await checkAntigravityAccess({
                account_ids: accountIds,
                deep_probe: deepProbe,
                auto_onboard: autoOnboard,
            });
            setCheckResult(res);
            await onRefreshAccounts();
            showToast(
                t('accounts.access.done_toast', {
                    eligible: res.eligible_count,
                    ineligible: res.ineligible_count,
                    defaultValue: `权限检测完成：有登录权限 ${res.eligible_count} 个，无权限 ${res.ineligible_count} 个`,
                }),
                res.ineligible_count > 0 ? 'warning' : 'success'
            );
        } catch (err) {
            showToast(`${t('common.error')}: ${err}`, 'error');
        } finally {
            setIsRunning(false);
            setProgress(null);
        }
    };

    const filteredItems = useMemo(() => {
        if (!checkResult) return [];
        const q = searchText.trim().toLowerCase();
        return checkResult.items.filter((item) => {
            const { access } = item;
            if (q) {
                const hay = `${item.email} ${access.status} ${access.reason_code || ''} ${access.reason_message || ''} ${access.tier_id || ''} ${access.project_id || ''}`.toLowerCase();
                if (!hay.includes(q)) return false;
            }
            switch (resultFilter) {
                case 'eligible':
                    return access.eligible;
                case 'ineligible_all':
                    return !access.eligible && access.status !== 'unknown';
                case 'restricted':
                    return (
                        !access.eligible &&
                        ['ineligible', 'age_restricted', 'region_restricted', 'workspace_restricted'].includes(
                            access.status
                        )
                    );
                case 'validation':
                    return access.status === 'validation_required';
                case 'banned':
                    return access.status === 'tos_banned';
                case 'token_invalid':
                    return access.status === 'token_invalid';
                case 'unknown':
                    return access.status === 'unknown';
                default:
                    return true;
            }
        });
    }, [checkResult, resultFilter, searchText]);

    const handleOpenExternalUrl = async (url: string) => {
        try {
            if (isTauri()) {
                const { openUrl } = await import('@tauri-apps/plugin-opener');
                await openUrl(url);
            } else {
                window.open(url, '_blank', 'noopener,noreferrer');
            }
        } catch {
            await copyToClipboard(url);
            showToast('链接已复制到剪贴板', 'success');
        }
    };

    if (!isOpen) return null;

    const eligibleIdsFromResult = checkResult
        ? checkResult.items.filter((i) => i.access.eligible).map((i) => i.account_id)
        : [];
    const ineligibleIdsFromResult = checkResult
        ? checkResult.items
              .filter((i) => !i.access.eligible && i.access.status !== 'unknown')
              .map((i) => i.account_id)
        : [];

    return (
        <div
            className="fixed inset-0 z-50 flex items-center justify-center bg-black/50 backdrop-blur-xs p-4"
            onClick={() => {
                if (!isRunning) onClose();
            }}
        >
            <div
                className="w-full max-w-4xl max-h-[88vh] flex flex-col rounded-2xl bg-white dark:bg-base-100 border border-gray-200 dark:border-base-300 shadow-2xl overflow-hidden"
                onClick={(e) => e.stopPropagation()}
            >
                {/* Header */}
                <div className="flex-none flex items-start justify-between gap-4 px-5 py-4 border-b border-gray-100 dark:border-base-200 bg-gray-50/70 dark:bg-base-200/50">
                    <div>
                        <h2 className="text-base font-bold text-gray-900 dark:text-base-content flex items-center gap-2">
                            <ShieldCheck className="w-4 h-4 text-emerald-600 dark:text-emerald-400" />
                            <span>{t('accounts.access.modal_title', '反重力登录权限检测')}</span>
                        </h2>
                        <p className="text-xs text-gray-500 dark:text-gray-400 mt-0.5">
                            {t(
                                'accounts.access.modal_subtitle',
                                '通过 OAuth 凭证、loadCodeAssist 准入接口、配额控制面与真实推理探针四层校验账号能否正常登录反重力'
                            )}
                        </p>
                    </div>
                    <button
                        type="button"
                        disabled={isRunning}
                        onClick={onClose}
                        className="p-1.5 rounded-lg text-gray-400 hover:text-gray-700 dark:hover:text-gray-200 hover:bg-gray-100 dark:hover:bg-base-200 transition-colors disabled:opacity-40"
                    >
                        <X className="w-4 h-4" />
                    </button>
                </div>

                {/* Scope Bar */}
                <div className="flex-none flex flex-wrap items-center justify-between gap-2 px-5 py-2.5 border-b border-gray-100 dark:border-base-200 bg-white dark:bg-base-100">
                    <div className="text-xs text-gray-600 dark:text-gray-300 font-medium">
                        检测链路：<span className="font-mono text-[11px]">OAuth Refresh → loadCodeAssist (ineligibleTiers) → QuotaSummary → generateContent</span>
                    </div>

                    {selectedIds.size > 0 ? (
                        <div className="inline-flex items-center rounded-lg border border-gray-200 dark:border-base-300 p-0.5 bg-gray-50 dark:bg-base-200 text-[11px]">
                            <button
                                type="button"
                                disabled={isRunning}
                                onClick={() => setScopeMode('selected')}
                                className={cn(
                                    'px-2.5 py-1 rounded-md font-medium transition-colors',
                                    scopeMode === 'selected'
                                        ? 'bg-emerald-600 text-white'
                                        : 'text-gray-600 dark:text-gray-300 hover:text-gray-900'
                                )}
                            >
                                已选账号 ({selectedIds.size})
                            </button>
                            <button
                                type="button"
                                disabled={isRunning}
                                onClick={() => setScopeMode('all')}
                                className={cn(
                                    'px-2.5 py-1 rounded-md font-medium transition-colors',
                                    scopeMode === 'all'
                                        ? 'bg-emerald-600 text-white'
                                        : 'text-gray-600 dark:text-gray-300 hover:text-gray-900'
                                )}
                            >
                                全部账号 ({accounts.length})
                            </button>
                        </div>
                    ) : (
                        <span className="text-xs text-gray-500 dark:text-gray-400 px-2.5 py-1 rounded-lg bg-gray-100/80 dark:bg-base-200">
                            全部本地账号 ({accounts.length} 个)
                        </span>
                    )}
                </div>

                {/* Body */}
                <div className="flex-1 overflow-y-auto p-5 space-y-4">
                    {/* Overview Cards */}
                    <div className="grid grid-cols-2 sm:grid-cols-4 gap-3">
                        <div className="p-3 rounded-xl border border-gray-200/80 dark:border-base-300 bg-white dark:bg-base-100">
                            <div className="text-[11px] text-gray-500 dark:text-gray-400">候选账号</div>
                            <div className="text-xl font-bold text-gray-900 dark:text-base-content font-mono mt-0.5">
                                {preOverview.total}
                            </div>
                        </div>
                        <div className="p-3 rounded-xl border border-emerald-200/70 dark:border-emerald-800/40 bg-emerald-50/40 dark:bg-emerald-950/20">
                            <div className="text-[11px] text-emerald-700 dark:text-emerald-300">可登录反重力</div>
                            <div className="text-xl font-bold text-emerald-700 dark:text-emerald-300 font-mono mt-0.5">
                                {preOverview.eligible}
                            </div>
                        </div>
                        <div className="p-3 rounded-xl border border-rose-200/70 dark:border-rose-800/40 bg-rose-50/40 dark:bg-rose-950/20">
                            <div className="text-[11px] text-rose-700 dark:text-rose-300">无权限 / 受限</div>
                            <div className="text-xl font-bold text-rose-700 dark:text-rose-300 font-mono mt-0.5">
                                {preOverview.ineligible}
                            </div>
                        </div>
                        <div className="p-3 rounded-xl border border-gray-200/70 dark:border-base-300 bg-gray-50/60 dark:bg-base-200/30">
                            <div className="text-[11px] text-gray-600 dark:text-gray-400">尚未检测 / 待重试</div>
                            <div className="text-xl font-bold text-gray-700 dark:text-gray-300 font-mono mt-0.5">
                                {preOverview.unchecked}
                            </div>
                        </div>
                    </div>

                    {/* Options & Action Trigger */}
                    <div className="p-4 rounded-xl border border-gray-200 dark:border-base-300 bg-white dark:bg-base-100 flex flex-col md:flex-row md:items-center justify-between gap-4">
                        <div className="space-y-2">
                            <label className="flex items-center gap-2 text-xs text-gray-700 dark:text-gray-200 cursor-pointer select-none">
                                <input
                                    type="checkbox"
                                    checked={deepProbe}
                                    disabled={isRunning}
                                    onChange={(e) => setDeepProbe(e.target.checked)}
                                    className="rounded border-gray-300 text-emerald-600 focus:ring-emerald-500"
                                />
                                <span className="font-medium">
                                    {t(
                                        'accounts.access.deep_probe',
                                        '启用真实推理探针 (v1internal:generateContent)，识别 loadCodeAssist 仍返回 200 的隐藏 TOS 封禁'
                                    )}
                                </span>
                            </label>
                            <label className="flex items-center gap-2 text-xs text-gray-600 dark:text-gray-300 cursor-pointer select-none">
                                <input
                                    type="checkbox"
                                    checked={autoOnboard}
                                    disabled={isRunning}
                                    onChange={(e) => setAutoOnboard(e.target.checked)}
                                    className="rounded border-gray-300 text-emerald-600 focus:ring-emerald-500"
                                />
                                <span>
                                    {t(
                                        'accounts.access.auto_onboard',
                                        '对“有资格但尚未首次激活”的新号自动调用 onboardUser 完成首次开通'
                                    )}
                                </span>
                            </label>
                        </div>

                        <button
                            type="button"
                            disabled={isRunning || targetAccounts.length === 0}
                            onClick={handleStartCheck}
                            className="px-4 py-2.5 rounded-xl bg-emerald-600 hover:bg-emerald-700 text-white text-xs font-semibold flex items-center justify-center gap-2 shadow-xs transition-all disabled:opacity-50 shrink-0"
                        >
                            {isRunning ? (
                                <>
                                    <RefreshCw className="w-4 h-4 animate-spin" />
                                    <span>{t('accounts.access.checking', '正在逐层检测权限...')}</span>
                                </>
                            ) : (
                                <>
                                    <ShieldCheck className="w-4 h-4" />
                                    <span>
                                        {t('accounts.access.start_check', '开始检测反重力权限')} ({targetAccounts.length})
                                    </span>
                                </>
                            )}
                        </button>
                    </div>

                    {/* Live Progress Bar */}
                    {isRunning && (
                        <div className="p-3.5 rounded-xl border border-emerald-200 dark:border-emerald-800/50 bg-emerald-50/50 dark:bg-emerald-950/25 space-y-2">
                            <div className="flex items-center justify-between text-xs">
                                <span className="font-medium text-emerald-800 dark:text-emerald-300 truncate pr-2">
                                    {progress?.current_email
                                        ? `正在检测: ${progress.current_email}`
                                        : t('accounts.access.checking', '正在逐层检测权限...')}
                                </span>
                                {progress && progress.total > 0 && (
                                    <span className="font-mono font-semibold text-emerald-800 dark:text-emerald-300 shrink-0">
                                        {progress.current} / {progress.total}
                                    </span>
                                )}
                            </div>
                            <div className="w-full h-2 rounded-full bg-emerald-100 dark:bg-emerald-900/40 overflow-hidden">
                                <div
                                    className="h-2 rounded-full bg-emerald-600 transition-all duration-300"
                                    style={{
                                        width:
                                            progress && progress.total > 0
                                                ? `${Math.min(100, Math.round((progress.current / progress.total) * 100))}%`
                                                : '30%',
                                    }}
                                />
                            </div>
                            {progress && (
                                <div className="flex items-center gap-4 text-[11px] font-mono text-gray-600 dark:text-gray-300">
                                    <span className="text-emerald-700 dark:text-emerald-300">
                                        有权限: {progress.eligible_count}
                                    </span>
                                    <span className="text-rose-600 dark:text-rose-400">
                                        无权限: {progress.ineligible_count}
                                    </span>
                                    {progress.unknown_count > 0 && (
                                        <span className="text-gray-500">
                                            网络异常: {progress.unknown_count}
                                        </span>
                                    )}
                                </div>
                            )}
                        </div>
                    )}

                    {/* Detailed Results */}
                    {checkResult && (
                        <div className="space-y-3">
                            {/* Quick Batch Follow-up Actions */}
                            <div className="flex flex-wrap items-center justify-between gap-2 p-2.5 rounded-xl bg-gray-50 dark:bg-base-200/50 border border-gray-200/70 dark:border-base-300">
                                <div className="flex flex-wrap items-center gap-1.5">
                                    {ineligibleIdsFromResult.length > 0 && onSelectAccountIds && (
                                        <button
                                            type="button"
                                            onClick={() => {
                                                onSelectAccountIds(ineligibleIdsFromResult);
                                                showToast(
                                                    `已在列表中勾选 ${ineligibleIdsFromResult.length} 个无反重力权限账号`,
                                                    'success'
                                                );
                                                onClose();
                                            }}
                                            className="px-2.5 py-1.5 rounded-lg bg-rose-50 hover:bg-rose-100 dark:bg-rose-950/40 text-rose-700 dark:text-rose-300 border border-rose-200 dark:border-rose-800/50 text-xs font-semibold flex items-center gap-1.5 transition-colors"
                                        >
                                            <AlertCircle className="w-3.5 h-3.5" />
                                            <span>
                                                {t('accounts.access.select_ineligible', {
                                                    count: ineligibleIdsFromResult.length,
                                                    defaultValue: `勾选无权限账号 (${ineligibleIdsFromResult.length})`,
                                                })}
                                            </span>
                                        </button>
                                    )}
                                    {eligibleIdsFromResult.length > 0 && onSelectAccountIds && (
                                        <button
                                            type="button"
                                            onClick={() => {
                                                onSelectAccountIds(eligibleIdsFromResult);
                                                showToast(
                                                    `已在列表中勾选 ${eligibleIdsFromResult.length} 个有反重力权限账号`,
                                                    'success'
                                                );
                                                onClose();
                                            }}
                                            className="px-2.5 py-1.5 rounded-lg bg-emerald-50 hover:bg-emerald-100 dark:bg-emerald-950/40 text-emerald-700 dark:text-emerald-300 border border-emerald-200 dark:border-emerald-800/50 text-xs font-semibold flex items-center gap-1.5 transition-colors"
                                        >
                                            <Check className="w-3.5 h-3.5" />
                                            <span>
                                                {t('accounts.access.select_eligible', {
                                                    count: eligibleIdsFromResult.length,
                                                    defaultValue: `勾选有权限账号 (${eligibleIdsFromResult.length})`,
                                                })}
                                            </span>
                                        </button>
                                    )}
                                    {eligibleIdsFromResult.length > 0 && onUploadEligibleToSupplier && (
                                        <button
                                            type="button"
                                            onClick={() => {
                                                onUploadEligibleToSupplier(eligibleIdsFromResult);
                                            }}
                                            className="px-2.5 py-1.5 rounded-lg bg-blue-600 hover:bg-blue-700 text-white text-xs font-semibold flex items-center gap-1.5 transition-colors"
                                        >
                                            <Upload className="w-3.5 h-3.5" />
                                            <span>将有权限账号批量上台 ({eligibleIdsFromResult.length})</span>
                                        </button>
                                    )}
                                </div>

                                <div className="relative w-52">
                                    <Search className="w-3.5 h-3.5 text-gray-400 absolute left-2.5 top-1/2 -translate-y-1/2" />
                                    <input
                                        type="text"
                                        value={searchText}
                                        onChange={(e) => setSearchText(e.target.value)}
                                        placeholder="搜索邮箱 / 原因码..."
                                        className="w-full pl-8 pr-3 py-1 rounded-lg text-xs bg-white dark:bg-base-100 text-gray-900 dark:text-base-content border border-gray-200 dark:border-base-300 focus:outline-none focus:ring-1 focus:ring-emerald-500"
                                    />
                                </div>
                            </div>

                            {/* Filter Pills */}
                            <div className="flex flex-wrap items-center gap-1.5 text-xs">
                                <button
                                    type="button"
                                    onClick={() => setResultFilter('all')}
                                    className={cn(
                                        'px-2.5 py-1 rounded-lg font-medium border transition-colors',
                                        resultFilter === 'all'
                                            ? 'bg-gray-900 text-white border-gray-900 dark:bg-white dark:text-gray-900'
                                            : 'bg-white dark:bg-base-100 text-gray-600 dark:text-gray-300 border-gray-200 dark:border-base-300'
                                    )}
                                >
                                    全部 ({checkResult.total_checked})
                                </button>
                                <button
                                    type="button"
                                    onClick={() => setResultFilter('eligible')}
                                    className={cn(
                                        'px-2.5 py-1 rounded-lg font-medium border transition-colors',
                                        resultFilter === 'eligible'
                                            ? 'bg-emerald-600 text-white border-emerald-600'
                                            : 'bg-white dark:bg-base-100 text-emerald-700 dark:text-emerald-300 border-gray-200 dark:border-base-300'
                                    )}
                                >
                                    有登录权限 ({checkResult.eligible_count})
                                </button>
                                <button
                                    type="button"
                                    onClick={() => setResultFilter('ineligible_all')}
                                    className={cn(
                                        'px-2.5 py-1 rounded-lg font-medium border transition-colors',
                                        resultFilter === 'ineligible_all'
                                            ? 'bg-rose-600 text-white border-rose-600'
                                            : 'bg-white dark:bg-base-100 text-rose-700 dark:text-rose-300 border-gray-200 dark:border-base-300'
                                    )}
                                >
                                    无权限汇总 ({checkResult.ineligible_count})
                                </button>
                                {checkResult.restricted_count > 0 && (
                                    <button
                                        type="button"
                                        onClick={() => setResultFilter('restricted')}
                                        className={cn(
                                            'px-2.5 py-1 rounded-lg font-medium border transition-colors',
                                            resultFilter === 'restricted'
                                                ? 'bg-orange-600 text-white border-orange-600'
                                                : 'bg-white dark:bg-base-100 text-orange-700 dark:text-orange-300 border-gray-200 dark:border-base-300'
                                        )}
                                    >
                                        资格/年龄/锁区/企业受限 ({checkResult.restricted_count})
                                    </button>
                                )}
                                {checkResult.validation_required_count > 0 && (
                                    <button
                                        type="button"
                                        onClick={() => setResultFilter('validation')}
                                        className={cn(
                                            'px-2.5 py-1 rounded-lg font-medium border transition-colors',
                                            resultFilter === 'validation'
                                                ? 'bg-amber-600 text-white border-amber-600'
                                                : 'bg-white dark:bg-base-100 text-amber-700 dark:text-amber-300 border-gray-200 dark:border-base-300'
                                        )}
                                    >
                                        需人机验证 ({checkResult.validation_required_count})
                                    </button>
                                )}
                                {checkResult.tos_banned_count > 0 && (
                                    <button
                                        type="button"
                                        onClick={() => setResultFilter('banned')}
                                        className={cn(
                                            'px-2.5 py-1 rounded-lg font-medium border transition-colors',
                                            resultFilter === 'banned'
                                                ? 'bg-red-600 text-white border-red-600'
                                                : 'bg-white dark:bg-base-100 text-red-700 dark:text-red-300 border-gray-200 dark:border-base-300'
                                        )}
                                    >
                                        TOS 封禁 ({checkResult.tos_banned_count})
                                    </button>
                                )}
                                {checkResult.token_invalid_count > 0 && (
                                    <button
                                        type="button"
                                        onClick={() => setResultFilter('token_invalid')}
                                        className={cn(
                                            'px-2.5 py-1 rounded-lg font-medium border transition-colors',
                                            resultFilter === 'token_invalid'
                                                ? 'bg-rose-700 text-white border-rose-700'
                                                : 'bg-white dark:bg-base-100 text-rose-700 dark:text-rose-300 border-gray-200 dark:border-base-300'
                                        )}
                                    >
                                        凭证失效 ({checkResult.token_invalid_count})
                                    </button>
                                )}
                                {checkResult.unknown_count > 0 && (
                                    <button
                                        type="button"
                                        onClick={() => setResultFilter('unknown')}
                                        className={cn(
                                            'px-2.5 py-1 rounded-lg font-medium border transition-colors',
                                            resultFilter === 'unknown'
                                                ? 'bg-gray-600 text-white border-gray-600'
                                                : 'bg-white dark:bg-base-100 text-gray-600 dark:text-gray-300 border-gray-200 dark:border-base-300'
                                        )}
                                    >
                                        网络待重试 ({checkResult.unknown_count})
                                    </button>
                                )}
                            </div>

                            {/* Result Table */}
                            <div className="rounded-xl border border-gray-200 dark:border-base-300 overflow-hidden max-h-72 overflow-y-auto">
                                <table className="w-full text-left text-xs">
                                    <thead className="bg-gray-50 dark:bg-base-200 text-gray-600 dark:text-gray-300 sticky top-0 z-10">
                                        <tr>
                                            <th className="px-3 py-2 font-semibold">账号邮箱</th>
                                            <th className="px-3 py-2 font-semibold">反重力登录权限</th>
                                            <th className="px-3 py-2 font-semibold">套餐档位 / 项目</th>
                                            <th className="px-3 py-2 font-semibold">原因码与诊断详情</th>
                                        </tr>
                                    </thead>
                                    <tbody className="divide-y divide-gray-100 dark:divide-base-200 bg-white dark:bg-base-100">
                                        {filteredItems.map((item) => {
                                            const { access } = item;
                                            const actionUrl = access.validation_url || access.appeal_url;
                                            return (
                                                <tr
                                                    key={item.account_id}
                                                    className="hover:bg-gray-50/80 dark:hover:bg-base-200/50"
                                                >
                                                    <td
                                                        className="px-3 py-2 font-medium text-gray-900 dark:text-base-content truncate max-w-[190px]"
                                                        title={item.email}
                                                    >
                                                        {item.email}
                                                    </td>
                                                    <td className="px-3 py-2 whitespace-nowrap">
                                                        <AntigravityAccessBadge access={access} size="md" />
                                                    </td>
                                                    <td className="px-3 py-2 font-mono text-[11px] text-gray-600 dark:text-gray-300">
                                                        {access.tier_id || access.project_id ? (
                                                            <div className="flex flex-wrap items-center gap-1">
                                                                {access.tier_id && (
                                                                    <span className="px-1.5 py-0.5 rounded bg-gray-100 dark:bg-base-200 text-[10px]">
                                                                        {access.tier_id}
                                                                    </span>
                                                                )}
                                                                {access.project_id && (
                                                                    <span className="text-gray-400 truncate max-w-[140px]" title={access.project_id}>
                                                                        {access.project_id}
                                                                    </span>
                                                                )}
                                                            </div>
                                                        ) : (
                                                            <span className="text-gray-400">-</span>
                                                        )}
                                                    </td>
                                                    <td className="px-3 py-2 text-[11px] max-w-[300px]">
                                                        <div className="flex flex-col gap-1">
                                                            {access.eligible ? (
                                                                <span className="text-emerald-700 dark:text-emerald-300 flex items-center gap-1">
                                                                    <CheckCircle2 className="w-3 h-3 shrink-0" />
                                                                    <span>
                                                                        {access.reason_message ||
                                                                            (access.data_plane_verified
                                                                                ? '准入与真实推理探针均核验通过'
                                                                                : '控制面准入核验通过')}
                                                                    </span>
                                                                </span>
                                                            ) : (
                                                                <div className="text-gray-700 dark:text-gray-300 break-words">
                                                                    {access.reason_code && (
                                                                        <span className="font-mono font-semibold text-rose-600 dark:text-rose-400 mr-1.5">
                                                                            [{access.reason_code}]
                                                                        </span>
                                                                    )}
                                                                    <span>{access.reason_message || '无访问权限'}</span>
                                                                </div>
                                                            )}

                                                            {actionUrl && (
                                                                <div className="flex items-center gap-2 pt-0.5">
                                                                    <button
                                                                        type="button"
                                                                        onClick={() => void handleOpenExternalUrl(actionUrl)}
                                                                        className="inline-flex items-center gap-1 text-blue-600 dark:text-blue-400 hover:underline font-medium"
                                                                    >
                                                                        <span>
                                                                            {access.validation_url ? '打开验证链接' : '打开申诉链接'}
                                                                        </span>
                                                                        <ArrowUpRight className="w-3 h-3" />
                                                                    </button>
                                                                    <button
                                                                        type="button"
                                                                        onClick={() => {
                                                                            void copyToClipboard(actionUrl);
                                                                            showToast('链接已复制', 'success');
                                                                        }}
                                                                        className="inline-flex items-center gap-0.5 text-gray-500 hover:text-gray-800 dark:hover:text-gray-200"
                                                                    >
                                                                        <Copy className="w-3 h-3" />
                                                                        <span>复制</span>
                                                                    </button>
                                                                </div>
                                                            )}
                                                        </div>
                                                    </td>
                                                </tr>
                                            );
                                        })}
                                    </tbody>
                                </table>
                            </div>
                        </div>
                    )}
                </div>
            </div>
        </div>
    );
}

export default AntigravityAccessModal;
