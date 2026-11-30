#!/usr/bin/env ruby
# Reference implementation copied from meow-headless/build-config.rb for
# golden tests. The personal DIRECT rule is replaced with example.test.
# Do not use at runtime.
# Build the headless mihomo config from a Clash-format subscription/config.
# Usage: build-config.rb <source.yaml> <output.yaml>

require 'yaml'

src, dst = ARGV
abort 'usage: build-config.rb <source.yaml> <output.yaml>' unless src && dst

cfg = YAML.load_file(src)
abort 'source is not a YAML mapping' unless cfg.is_a?(Hash)

# --- fixed runtime settings -------------------------------------------------
cfg['mode'] = 'rule'
cfg['mixed-port'] = 7890
cfg['allow-lan'] = false
cfg['bind-address'] = '*'
cfg['log-level'] = 'warning'
cfg['ipv6'] = true
cfg['external-controller'] = '127.0.0.1:9090'
cfg['secret'] = ''
cfg['unified-delay'] = true

# Clash Verge / Linux-only leftovers
%w[port socks-port redir-port tproxy-port
   external-controller-unix external-controller-cors].each { |k| cfg.delete(k) }

cfg['profile'] = {} unless cfg['profile'].is_a?(Hash)
cfg['profile']['store-selected'] = true

# --- TUN --------------------------------------------------------------------
cfg['tun'] = {
  'enable' => true,
  'stack' => 'gvisor',
  'auto-route' => true,
  'strict-route' => false,
  'auto-detect-interface' => true,
  'dns-hijack' => ['any:53'],
}

# --- DNS (same values Clash Verge generated and that currently work) --------
cfg['dns'] = {
  'enable' => true,
  'ipv6' => true,
  'default-nameserver' => ['223.5.5.5', '119.29.29.29'],
  'enhanced-mode' => 'fake-ip',
  'fake-ip-range' => '198.18.0.1/16',
  'fake-ip-range6' => '2001:2::0/64',
  'use-hosts' => true,
  'nameserver' => [
    '223.5.5.5',
    '119.29.29.29',
    'https://223.5.5.5/dns-query',
    'https://120.53.53.53/dns-query',
    'https://dns.alidns.com/dns-query',
    'https://doh.pub/dns-query',
  ],
  'proxy-server-nameserver' => [
    '223.5.5.5',
    '119.29.29.29',
    'https://223.5.5.5/dns-query',
    'https://120.53.53.53/dns-query',
    'https://dns.alidns.com/dns-query',
    'https://doh.pub/dns-query',
  ],
}

# --- keep the fixture's custom DIRECT rule --------
rules = cfg['rules']
abort 'source has no rules' unless rules.is_a?(Array)
direct_rule = 'DOMAIN-SUFFIX,example.test,DIRECT'
cfg['rules'] = [direct_rule] + rules.reject { |r| r == direct_rule }

abort 'source has no proxies' if !cfg['proxies'].is_a?(Array) || cfg['proxies'].empty?
abort 'source has no proxy-groups' if !cfg['proxy-groups'].is_a?(Array) || cfg['proxy-groups'].empty?

# --- region-scoped auto groups ---------------------------------------------
# The provider's 自动选择 tests all nodes only every 2 hours, so it cannot
# react when a node gets congested in the evening. These groups re-test every
# 5 minutes but stay inside one region, which is what manual switching did.
regions = {
  '香港' => /香港|HK|Hong ?Kong/i,
  '台湾' => /台湾|台灣|TW|Taiwan/i,
  '日本' => /日本|JP|Japan/i,
  '新加坡' => /新加坡|狮城|SG|Singapore/i,
  '美国' => /美国|US|United States|洛杉矶|圣何塞|西雅图/i,
  '韩国' => /韩国|KR|Korea|首尔/i,
}

groups = cfg['proxy-groups']
select = groups.find { |g| g['name'] == '节点选择' }
abort 'source has no 节点选择 group' unless select

node_names = cfg['proxies'].map { |p| p['name'].to_s }
# These two are informational pseudo-nodes, not real servers.
node_names.reject! { |n| n =~ /剩余流量|套餐到期/ }

# Make the provider's global auto group usable too: HTTPS test URL, no dead
# info nodes, and re-test every 10 minutes instead of every 2 hours.
auto = groups.find { |g| g['name'] == '自动选择' }
if auto
  auto['url'] = 'https://www.gstatic.com/generate_204'
  auto['interval'] = 600
  auto['tolerance'] = 50
  auto['lazy'] = true
  if auto['proxies'].is_a?(Array)
    auto['proxies'] = auto['proxies'].reject { |n| n.to_s =~ /剩余流量|套餐到期/ }
  end
end

region_groups = []
regions.each do |region, pattern|
  members = node_names.select { |n| n =~ pattern }
  next if members.size < 2

  name = "#{region}-自动"
  next if groups.any? { |g| g['name'] == name }

  region_groups << {
    'name' => name,
    'type' => 'url-test',
    'proxies' => members,
    'url' => 'https://www.gstatic.com/generate_204',
    'interval' => 300,
    'tolerance' => 50,
    'lazy' => true, # 没被选中时不后台测速，省流量
  }
end

unless region_groups.empty?
  groups.unshift(*region_groups)
  select['proxies'] = region_groups.map { |g| g['name'] } + Array(select['proxies'])
end

# --- meow-rs variant --------------------------------------------------------
# Build with MEOW=1 to emit a config for meow-rs. Keep the mihomo config
# untouched (the default) so both can coexist during a trial.
if ENV['MEOW'] == '1'
  cfg['tun'] = {
    'enable' => true,
    'stack' => 'lwip',
    'auto-route' => true,
    'dns-hijack' => ['any:53'],
    'mtu' => 1500,
    'inet6-address' => 'fdfe:dcba:9876::1/126',
  }
  cfg['dns'].delete('ipv6')
  cfg['dns']['listen'] = '127.0.0.1:1053'
  cfg['ipv6'] = true
  cfg['max-connections'] = 4096
  cfg['log-level'] = ENV['MEOW_LOG_LEVEL'] || 'warning'
end

File.write(dst, YAML.dump(cfg))
