(() => {
  /* Mobile sidebar navigation. */
  const menuButton = document.querySelector('.mobile-menu');
  const sidebar = document.querySelector('.sidebar');

  if (menuButton && sidebar) {
    const closeMenu = ({ restoreFocus = false } = {}) => {
      sidebar.classList.remove('nav-open');
      menuButton.setAttribute('aria-expanded', 'false');
      menuButton.textContent = 'Menu ☰';
      if (restoreFocus) {
        menuButton.focus();
      }
    };

    menuButton.addEventListener('click', () => {
      const isOpen = sidebar.classList.toggle('nav-open');
      menuButton.setAttribute('aria-expanded', String(isOpen));
      menuButton.textContent = isOpen ? 'Close ×' : 'Menu ☰';
    });

    sidebar.querySelectorAll('#site-nav a').forEach((link) => {
      link.addEventListener('click', () => closeMenu());
    });

    document.addEventListener('keydown', (event) => {
      if (event.key === 'Escape' && sidebar.classList.contains('nav-open')) {
        closeMenu({ restoreFocus: true });
      }
    });

    const desktop = window.matchMedia('(min-width: 701px)');
    const handleLayoutChange = (event) => {
      if (event.matches) {
        closeMenu();
      }
    };

    if (desktop.addEventListener) {
      desktop.addEventListener('change', handleLayoutChange);
    } else {
      desktop.addListener(handleLayoutChange);
    }
  }

  /* Interactive Rust roadmap: hover and keyboard focus preview each phase. */
  const roadmapRail = document.querySelector('.phase-rail--interactive');

  if (roadmapRail) {
    const phases = Array.from(roadmapRail.querySelectorAll('.phase-seg'));
    const detail = document.querySelector('#phase-detail');
    const numberElement = document.querySelector('#phase-number');
    const statusElement = document.querySelector('#phase-status');
    const titleElement = document.querySelector('#phase-title');
    const summaryElement = document.querySelector('#phase-summary');

    if (phases.length && detail && numberElement && statusElement && titleElement && summaryElement) {
      const defaultPhase = phases.find((phase) => phase.classList.contains('is-current')) || phases[0];

      const render = (phase) => {
        const isPlanned = phase.dataset.status === 'Planned';
        numberElement.textContent = phase.dataset.phase;
        statusElement.textContent = phase.dataset.status;
        statusElement.classList.toggle('is-planned', isPlanned);
        titleElement.textContent = `Phase ${phase.dataset.phase} — ${phase.dataset.title}`;
        summaryElement.textContent = phase.dataset.summary;
        detail.classList.toggle('is-planned', isPlanned);
      };

      const markActive = (phase) => {
        phases.forEach((item) => item.classList.toggle('is-active', item === phase));
      };

      const showPreview = (phase) => {
        markActive(phase);
        detail.classList.add('is-previewing');
        render(phase);
      };

      const showDefault = () => {
        markActive(defaultPhase);
        detail.classList.remove('is-previewing');
        render(defaultPhase);
      };

      phases.forEach((phase) => {
        phase.addEventListener('mouseenter', () => showPreview(phase));
        phase.addEventListener('mouseleave', showDefault);
        phase.addEventListener('focus', () => showPreview(phase));
        phase.addEventListener('blur', showDefault);
      });

      showDefault();
    }
  }

  /*
   * Ad slots keep their labelled placeholder until AdSense details are added.
   * Once an <ins class="adsbygoogle"> is present, AdSense reports its outcome
   * through data-ad-status. If the ad is unfilled or fails to render (for
   * example because a blocker prevented the script from running), replace the
   * placeholder with the support message. Ads themselves are never closable.
   */
  document.querySelectorAll('[data-ad-card]').forEach((card) => {
    const ad = card.querySelector('ins.adsbygoogle');
    const support = card.querySelector('[data-ad-support]');
    const placeholder = card.querySelector('[data-ad-placeholder]');

    if (!ad || !support) {
      return;
    }

    const showSupport = () => {
      if (placeholder) {
        placeholder.hidden = true;
      }
      support.hidden = false;
    };

    const showAd = () => {
      if (placeholder) {
        placeholder.hidden = true;
      }
      support.hidden = true;
    };

    const observer = new MutationObserver(() => {
      if (ad.dataset.adStatus === 'filled') {
        showAd();
      } else if (ad.dataset.adStatus === 'unfilled') {
        showSupport();
      }
    });

    observer.observe(ad, { attributes: true, attributeFilter: ['data-ad-status'] });

    window.setTimeout(() => {
      if (ad.dataset.adStatus === 'filled') {
        showAd();
      } else if (ad.getBoundingClientRect().height === 0) {
        showSupport();
      }
    }, 4000);
  });
})();
