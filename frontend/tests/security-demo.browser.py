"""对照产品原型与实际前端；需先启动 Vite 和安装 Python Playwright。"""
import argparse
from pathlib import Path
from playwright.sync_api import sync_playwright


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--origin', default='http://127.0.0.1:5187')
    parser.add_argument('--reference', default='/Users/wangte/Downloads/TNG-CPU-GPU-TEE-背调模式.html')
    args = parser.parse_args()
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(headless=True)
        page = browser.new_page(viewport={'width': 1440, 'height': 900}, device_scale_factor=1)
        errors = []
        page.on('pageerror', lambda error: errors.append(str(error)))
        page.goto(Path(args.reference).as_uri(), wait_until='load')
        page.locator('#c-log-name').wait_for(state='visible')
        page.screenshot(path='/tmp/req001-reference-1440.png')
        assert page.locator('#c-speed').input_value() == '0.5'
        assert page.locator('#m-pcie-forward').is_visible()
        page.locator('[data-flowstage="3"]').click()
        page.screenshot(path='/tmp/req001-reference-gpu-1440.png')

        page.add_init_script('''
          window.__demoTestCalls = [];
          window.__TAURI_INTERNALS__ = {
            metadata: { currentWindow: {label:'main'}, currentWebview: {label:'main'} },
            transformCallback: () => 1, unregisterCallback: () => {},
            invoke: async (command) => {
              window.__demoTestCalls.push(command);
              if (command === 'get_status') return {reachable:false,livez_ok:false,ready:false};
              if (command === 'proxy_endpoint') return [];
              if (command.includes('listen')) return 1;
              return null;
            }
          };
        ''')
        page.goto(args.origin, wait_until='networkidle')
        page.get_by_role('button', name='密态推理调试').click()
        page.get_by_role('tab', name='安全验证').click()
        frame = page.frame_locator('iframe[title="安全推理模拟演示"]')
        frame.locator('#c-log-name').wait_for(state='visible')
        assert not frame.locator('#demo-load-error').is_visible()
        assert frame.locator('#c-speed').input_value() == '0.5'
        assert frame.locator('#m-pcie-forward').is_visible()
        assert frame.locator('#m-pcie-return').is_visible()
        assert frame.locator('.c-canvas-head h3').get_attribute('title').startswith('模拟演示')
        assert not frame.locator('.c-footnote').is_visible()
        assert frame.locator('.c-toolbar select').evaluate_all(
            "(selects) => selects.every(select => getComputedStyle(select).appearance === 'none')"
        ), '工具栏下拉框应使用原型箭头，避免 WebView 原生外观'
        assert frame.locator('.demo-api-node').count() == 0
        assert frame.locator('.tee-glass-side').evaluate_all(
            "(sides) => sides.every(side => getComputedStyle(side).display === 'none')"
        ), 'CPU/GPU TEE 使用原型中的平面卡片'
        page.screenshot(path='/tmp/req001-client-1440.png')

        first_page = frame.locator('#v-client-rail').inner_text()
        frame.locator('#v-client-next').click()
        second_page = frame.locator('#v-client-rail').inner_text()
        assert '启动并发起建链' in first_page and '启动并发起建链' not in second_page
        assert '接收本地输入' in second_page
        frame.locator('#c-restart').click()
        frame.locator('[data-flowstage="1"]').click()
        assert frame.locator('#c-log-name').inner_text() == '校验可信通路'
        frame.locator('#c-tee-rail [data-action="12"]').click()
        assert frame.locator('#c-log-name').inner_text() == '校验模型与端点'
        assert frame.locator('#c-world').get_attribute('data-packet') == 'no'
        frame.locator('[data-flowstage="3"]').click()
        assert '引擎' in frame.locator('#c-log-name').inner_text()
        assert frame.locator('#c-tee-rail button').count() > 0
        page.screenshot(path='/tmp/req001-client-gpu-1440.png')
        frame.locator('#c-log-toggle').click()
        assert frame.locator('#c-detail-tools').is_visible()
        frame.locator('#c-raw-toggle').click()
        assert 'flow_step' in frame.locator('#c-detail-content').inner_text()
        assert '原始事件' in frame.locator('#c-detail-content').inner_text()
        frame.locator('#c-log-toggle').click()
        frame.locator('#b-tee-toggle').click()
        assert 'tee-zoom' in frame.locator('#c-world').get_attribute('class')
        frame.locator('#b-tee-toggle').click()
        frame.locator('#c-restart').click()

        frame.locator('#c-play').click()
        page.wait_for_timeout(500)
        assert frame.locator('#c-world').get_attribute('class') is not None
        assert 'c-animate' in frame.locator('#tng-unified-gateway').get_attribute('class')
        frame.locator('#c-play').click()
        paused = frame.locator('#c-live-sub').inner_text()
        page.wait_for_timeout(1100)
        assert frame.locator('#c-live-sub').inner_text() == paused
        frame.locator('#c-speed').select_option('0.25')
        frame.locator('#c-play').click()
        page.wait_for_timeout(600)
        assert frame.locator('#c-live-sub').inner_text() == paused
        frame.locator('#c-play').click()
        frame.locator('#c-restart').click()

        # 实际逐事件回放，记录显示顺序，避免只验证静态源码。
        child = page.locator('iframe[title="安全推理模拟演示"]').element_handle().content_frame()
        child.evaluate('''() => {
          window.__seenDemoSteps = [];
          window.__demoPacketStarts = [];
          window.__demoLogPhases = [];
          window.__demoGlyphStarts = [];
          window.__demoLogGeometry = [];
          window.__demoLogSources = [];
          window.__demoScenes = {};
          const node = document.querySelector('#c-log-name');
          const world = document.querySelector('#c-world');
          const packet = document.querySelector('#c-packet');
          const summary = document.querySelector('#c-log-summary');
          const log = document.querySelector('#c-log');
          packet.addEventListener('animationstart', e => {
            if (e.target === packet) window.__demoPacketStarts.push(Number(world.dataset.action));
          });
          world.addEventListener('animationstart', event => {
            if (event.animationName === 'action-before') {
              window.__demoGlyphStarts.push(Number(event.target.closest('[data-action]').dataset.action));
            }
          });
          const save = () => {
            const logBox = log.getBoundingClientRect();
            window.__demoLogGeometry.push([logBox.top - world.getBoundingClientRect().top, logBox.height]);
            const text = node.textContent;
            if (window.__seenDemoSteps.at(-1) !== text) window.__seenDemoSteps.push(text);
            const rows = summary.querySelectorAll('.c-event');
            if (rows.length) {
              const phase = [Number(world.dataset.action), rows.length];
              if (String(window.__demoLogPhases.at(-1)) !== String(phase)) {
                window.__demoLogPhases.push(phase);
                window.__demoLogSources.push(document.querySelector('#c-log-source').textContent);
                window.__demoScenes[phase.join(':')] = [world.dataset.encrypt, world.dataset.packet, packet.dataset.payload];
              }
            }
          };
          new MutationObserver(save).observe(summary, {childList:true,subtree:true});
          save();
        }''')
        frame.locator('#c-speed').select_option('4')
        frame.locator('#c-play').click()
        child.wait_for_function("() => document.querySelector('#c-status').textContent.includes('推理完成')", timeout=30000)
        summary = frame.locator('#c-log-summary')
        assert summary.locator('.c-event').count() == 2
        assert '本次请求完成' in summary.locator('.c-event').last.inner_text()
        assert summary.evaluate('(list) => list.scrollHeight <= list.clientHeight'), '收起态应完整展示最终动作的两条日志'
        assert child.evaluate('''() =>
          document.querySelector('#c-log').getBoundingClientRect().bottom <=
          document.querySelector('#c-world').getBoundingClientRect().bottom
        '''), '日志卡片应固定在主图内的底部'
        log_geometry = child.evaluate('() => window.__demoLogGeometry')
        for dimension, values in zip(('位置', '高度'), zip(*log_geometry)):
            movement = max(values) - min(values)
            assert movement <= 1, f'日志区{dimension}应在回放中保持稳定，实测变化 {movement:.1f}px'
        packets = child.evaluate('() => window.__demoPacketStarts')
        assert packets == [0, 1, 9, 20, 26, 29], f'传输动画应按动作顺序各播放一次，实际为 {packets}'
        order = [0, 1, 2, 6, 8, 9, 10, 11, 12, 13, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 29, 31, 32, 33]
        assert child.evaluate('() => window.__demoLogPhases') == [[action, count] for action in order for count in (1, 2)]
        scenes = child.evaluate('() => window.__demoScenes')
        assert scenes['8:1'][:2] == ['no', 'no']
        assert scenes['9:1'] == ['yes', 'yes', 'OHTTP 密文请求']
        assert scenes['12:1'][:2] == scenes['12:2'][:2] == ['no', 'no']
        glyphs = child.evaluate('() => window.__demoGlyphStarts')
        assert {8, 22, 25, 31} <= set(glyphs), f'关键加解密动作应有图标动效，实际为 {glyphs}'
        assert len(glyphs) == len(set(glyphs)), f'同一动作的图标动效不得重播，实际为 {glyphs}'
        seen = child.evaluate('() => window.__seenDemoSteps')
        expected = ['OHTTP 封装加密', '发送加密请求', '校验可信通路', '校验身份、路径与配额', '校验模型与端点', '校验组合度量', '查询 KV Cache', '调度已验证 GPU 节点', '确认 PCIe 加密链路', '引擎解密请求', '逐 Token 推理', '密文返回模型网关', '本地解密 Token']
        cursor = -1
        for name in expected:
            cursor = seen.index(name, cursor + 1)

        # 复用已有会话时，建链区的复核动作由客户端执行，不播放往返包。
        frame.locator('#c-scenario').evaluate("""select => {
          select.value = 'reuse';
          select.dispatchEvent(new Event('change', {bubbles:true}));
          window.__demoPacketStarts.length = 0;
          window.__demoLogPhases.length = 0;
          window.__demoLogSources.length = 0;
        }""")
        frame.locator('#c-play').click()
        child.wait_for_function("() => document.querySelector('#c-world').dataset.action === '6'")
        frame.locator('#c-play').click()
        assert child.evaluate('() => window.__demoPacketStarts') == []
        assert set(child.evaluate('() => window.__demoLogSources')) == {'客户端 TNG'}
        frame.locator('#c-log-toggle').click()
        frame.locator('#c-action-select').select_option('1')
        assert frame.locator('.m-cpu-zone.active').count() == 0
        assert frame.locator('#c-detail-content .c-event-detail code').all_text_contents() == [
            'attestation.cache_read.started', 'attestation.cache_read'
        ]

        # 证明验证失败时停在建链阶段，未开始处理业务输入。
        frame.locator('#c-scenario').evaluate("""select => {
          select.value = 'proofbad';
          select.dispatchEvent(new Event('change', {bubbles:true}));
          window.__demoLogPhases.length = 0;
        }""")
        frame.locator('#c-play').click()
        child.wait_for_function("() => document.querySelector('#c-log-mode').textContent.includes('流程终止')")
        assert {action for action, _ in child.evaluate('() => window.__demoLogPhases')} == {0, 1, 2}
        assert '业务载荷尚未发送' in frame.locator('#c-log-summary').inner_text()

        scenario = frame.locator('#c-scenario')
        scenario.evaluate("(select, value) => { select.value = value; select.dispatchEvent(new Event('change')); }", 'authbad')
        frame.locator('[data-flowstage="1"]').click()
        frame.locator('#c-tee-rail [data-action="11"]').click()
        assert '当前身份没有调用权限' in summary.inner_text()
        assert frame.locator('[data-flowstage="2"]').is_disabled()
        frame.locator('#c-log-toggle').click()
        frame.locator('[data-logtab="fields"]').click()
        assert '拒绝（示例）' in frame.locator('#c-detail-content').inner_text()

        scenario.evaluate("(select, value) => { select.value = value; select.dispatchEvent(new Event('change')); }", 'missing')
        frame.locator('[data-flowstage="7"]').click()
        frame.locator('#c-log-toggle').click()
        frame.locator('#c-action-select').select_option('33')
        frame.locator('[data-logtab="logs"]').click()
        assert '原始引擎证明待核验' in frame.locator('#c-detail-content').inner_text()
        assert '证据待核验' in frame.locator('#v-payload-readout').inner_text()

        frame.locator('#v-attack').select_option('tamper')
        frame.locator('#v-attack-run').click()
        child.wait_for_function("() => document.querySelector('#c-status').textContent.includes('阻断')", timeout=15000)
        assert '认证失败' in frame.locator('#c-log').inner_text()
        assert '未向 GPU 推理释放输入' in frame.locator('#c-log').inner_text()
        assert '未释放推理输入' in frame.locator('#v-payload-readout').inner_text()
        frame.locator('#c-focus').click()
        page.wait_for_function("document.querySelector('.security-demo-frame').classList.contains('focused')")
        frame.locator('#c-focus').click()
        page.wait_for_function("!document.querySelector('.security-demo-frame').classList.contains('focused')")
        # The compact layout must also reserve space for both phases of each action.
        page.set_viewport_size({'width': 1024, 'height': 760})
        frame.locator('#c-restart').click()
        child.evaluate('() => { window.__demoLogGeometry.length = 0; }')
        frame.locator('#c-scenario').select_option('ok')
        frame.locator('#c-speed').select_option('4')
        frame.locator('#c-play').click()
        child.wait_for_function("() => document.querySelector('#c-status').textContent.includes('推理完成')")
        assert summary.evaluate('(list) => list.scrollHeight <= list.clientHeight')
        compact_geometry = child.evaluate('() => window.__demoLogGeometry')
        assert len(compact_geometry) >= len(order) * 2
        for values in zip(*compact_geometry):
            assert max(values) - min(values) <= 1, '紧凑窗口的日志区位置与高度应保持稳定'

        calls = page.evaluate('window.__demoTestCalls')
        assert not any('inference' in call or 'attestation' in call for call in calls), calls
        assert not errors, errors
        print('Playback, pause, action ordering and single-start animation, stable logs at 1440×900 and 1024×760, attack, and focus passed.')
        print('Observed steps:', ' → '.join(seen))
        browser.close()


if __name__ == '__main__':
    main()
