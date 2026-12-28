// SPDX-License-Identifier: GPL-2.0
/*
 * i.MX 7: the bus clocks slowed down while the board has little to do.
 *
 * Mainline has no bus frequency driver for the i.MX 7, so the main AXI bus runs at 332 MHz and AHB at 135 MHz all the time.
 * Computing and memory do not use them: only what moves data through the buses gets slower (eMMC, SDIO, camera, display).
 * At rest AHB runs from the 24 MHz oscillator (IPG 12 MHz), and main AXI too while no display is on. **A display fetches its
 * picture through main AXI**: at 24 MHz a 480 x 800 panel showed stripes instead of the picture, at 41 MHz and above the
 * picture was whole. So while a display is on, AXI stays on its own source divided by axi_div (4: 83 MHz). The module hears
 * of the display from the frame buffer's blanking (FBIOBLANK, /sys/class/graphics/fb0/blank); a program that drives the
 * display some other way writes `lit` itself.
 *
 * The memory controller is also told to put the memory into self-refresh and power-down by itself whenever nothing has used it for
 * a few microseconds, and to stop the memory's clock meanwhile. The boot loader leaves that off; its PSCI code switches self-refresh
 * on at the first wake from suspend.
 * Measured on a board with an i.MX 7Dual and LPDDR3, awake with nothing to do, display off: 585 mW -> 464 mW from the clocks, and
 * 31 mW more from the memory (13 self-refresh, 3 power-down, 15 the clock).
 *
 * After a suspend the PLLs for Ethernet, sound and video run although Linux has switched them off: the first suspend sets their
 * OVERRIDE bits, which hand them to the clock controller's low-power logic, and that keeps them on whenever the chip runs. The
 * module gives them back to Linux at every wake, with or without rest: over 20 mW on the same board.
 *
 * Through a suspend the buses are from the oscillator in any case, from the moment the devices are down until just before they
 * come up. That matters when something keeps a PLL on while Linux sleeps, as a Cortex-M4 with work of its own does: on the same
 * board such a sleep took 99 mA with the buses at full speed and 65 mA with them at rest.
 *
 *   echo 1 > /sys/kernel/imx7_rest/rest     AHB from the oscillator, main AXI as the display allows, memory rests by itself
 *   echo 0 > /sys/kernel/imx7_rest/rest     as they were when the module was loaded
 *   cat /sys/kernel/imx7_rest/lit           1: a display is on (write it when the module cannot know)
 *   modprobe imx7-rest rest=1               rest from the start
 *   modprobe imx7-rest axi_div=8            main AXI at an eighth while a display is on (default 4)
 *   modprobe imx7-rest ddr=0                the clocks only (ddr=3: the memory rests, but its clock runs on)
 */
#include <linux/clk.h>
#include <linux/clk-provider.h>
#include <linux/fb.h>
#include <linux/io.h>
#include <linux/kobject.h>
#include <linux/math.h>
#include <linux/mfd/syscon.h>
#include <linux/module.h>
#include <linux/mutex.h>
#include <linux/of.h>
#include <linux/platform_device.h>
#include <linux/pm.h>
#include <linux/regmap.h>
#include <linux/suspend.h>
#include <linux/sysfs.h>
#include <dt-bindings/clock/imx7d-clock.h>

static struct clk *osc, *axi_src, *axi_fast, *axi_root, *ahb_src, *ahb_fast, *ahb_root, *pixel;
static unsigned long axi_fast_rate, ahb_fast_rate;
/* where the buses are: at full speed, at rest with a display to feed, at rest with none */
enum { FAST, LIT, DARK };
static int level = FAST;
static bool rest;		/* asked for */
static bool lit = true;		/* a display is on */
static bool asleep;		/* inside a suspend, between the devices going down and coming up */
static unsigned int axi_div = 4;
/*
 * DDR controller (uMCTL2): PWRCTL bit 0 selfref_en, bit 1 powerdown_en, bit 3 en_dfi_dram_clk_disable. All three may be written while
 * the memory is in use. The clock stops in self-refresh with any memory, in power-down too with LPDDR2 and LPDDR3.
 */
#define DDRC		0x307a0000
#define PWRCTL		0x30
#define DDR_REST	0xb
static unsigned int ddr = DDR_REST;
static void __iomem *ddrc;
static u32 pwrctl;
static DEFINE_MUTEX(lock);
static struct kobject *dir;

/* CCM_ANALOG: the PLLs that Linux powers down by itself when nothing uses them, and the bit that takes them out of its hands */
static struct regmap *anatop;
static const struct {
	unsigned int reg;
	u32 override;
} plls[] = {
	{ 0x0e0, BIT(13) },	/* Ethernet */
	{ 0x0f0, BIT(24) },	/* audio */
	{ 0x130, BIT(24) },	/* video */
};

static void plls_back(void)
{
	int i;

	for (i = 0; anatop && i < ARRAY_SIZE(plls); i++)
		regmap_write(anatop, plls[i].reg + 8, plls[i].override);	/* + 8: the register that clears bits */
}

static void ddr_set(bool on)
{
	if (ddrc)
		writel(on ? pwrctl | (ddr & DDR_REST) : pwrctl, ddrc + PWRCTL);
}

static int axi_to(int to)
{
	/* through full speed: on the way it is never slower than where it ends */
	int r = clk_set_parent(axi_src, axi_fast);

	if (!r)
		r = clk_set_rate(axi_root, axi_fast_rate);
	if (r || to == FAST)
		return r;
	if (to == LIT)
		return clk_set_rate(axi_root, DIV_ROUND_UP(axi_fast_rate, axi_div));
	return clk_set_parent(axi_src, osc);
}

static int ahb_to(bool slow)
{
	int r;

	if (slow) {
		/* the source first: AHB must never be faster than it was */
		r = clk_set_parent(ahb_src, osc);
		if (!r)
			r = clk_set_rate(ahb_root, clk_get_rate(osc));
		return r;
	}
	/* the divider first, for the same reason */
	r = clk_set_rate(ahb_root, clk_get_rate(osc) / DIV_ROUND_UP(clk_get_rate(ahb_fast), ahb_fast_rate));
	if (!r)
		r = clk_set_parent(ahb_src, ahb_fast);
	if (!r)
		r = clk_set_rate(ahb_root, ahb_fast_rate);
	return r;
}

/* The buses to where they belong now. Called with the lock held. */
static int apply(void)
{
	int to = asleep ? DARK : !rest ? FAST : lit ? LIT : DARK;
	int r;

	if (to == level)
		return 0;
	if (to == FAST) {
		r = ahb_to(false);
		if (!r)
			r = axi_to(FAST);
	} else {
		r = axi_to(to);
		if (!r && level == FAST) {
			r = ahb_to(true);
			if (r)
				axi_to(FAST);
		}
	}
	if (!r) {
		level = to;
		ddr_set(to != FAST);
	}
	return r;
}

static int woke(struct notifier_block *nb, unsigned long event, void *p)
{
	if (event != PM_POST_SUSPEND)
		return NOTIFY_DONE;
	mutex_lock(&lock);
	plls_back();
	/* the boot loader's suspend code writes PWRCTL on the way down and up */
	ddr_set(level != FAST);
	mutex_unlock(&lock);
	return NOTIFY_OK;
}

static struct notifier_block woke_nb = { .notifier_call = woke };

/*
 * At rest through every suspend: what stays on then (a PLL that a Cortex-M4 keeps) does not run the buses at full speed.
 * Late and early, so that a display is already off when AXI goes down and not yet on when it comes up.
 */
static int rest_late(struct device *dev)
{
	mutex_lock(&lock);
	asleep = true;
	if (apply())
		dev_warn(dev, "the buses stay as they are through this suspend\n");
	mutex_unlock(&lock);
	return 0;
}

static int rest_early(struct device *dev)
{
	mutex_lock(&lock);
	asleep = false;
	if (apply())
		dev_warn(dev, "the buses stay at rest\n");
	mutex_unlock(&lock);
	return 0;
}

static const struct dev_pm_ops rest_pm = { LATE_SYSTEM_SLEEP_PM_OPS(rest_late, rest_early) };
static struct platform_driver rest_driver = { .driver = { .name = "imx7-rest", .pm = pm_sleep_ptr(&rest_pm) } };
static struct platform_device *rest_dev;

/* A frame buffer was blanked or lit. Lighting it tells here after the display has started: its first picture may be lost. */
static int blanked(struct notifier_block *nb, unsigned long event, void *p)
{
	struct fb_event *e = p;

	if (event != FB_EVENT_BLANK)
		return NOTIFY_DONE;
	mutex_lock(&lock);
	lit = *(int *)e->data == FB_BLANK_UNBLANK;
	apply();
	mutex_unlock(&lock);
	return NOTIFY_OK;
}

static struct notifier_block blanked_nb = { .notifier_call = blanked };

static ssize_t rest_show(struct kobject *k, struct kobj_attribute *a, char *buf)
{
	return sysfs_emit(buf, "%d\n", rest);
}

static ssize_t store(bool *what, const char *buf, size_t n)
{
	bool on, was;
	int r = kstrtobool(buf, &on);

	if (r)
		return r;
	mutex_lock(&lock);
	was = *what;
	*what = on;
	r = apply();
	if (r)
		*what = was;
	mutex_unlock(&lock);
	return r ? r : n;
}

static ssize_t rest_store(struct kobject *k, struct kobj_attribute *a, const char *buf, size_t n)
{
	return store(&rest, buf, n);
}

static ssize_t lit_show(struct kobject *k, struct kobj_attribute *a, char *buf)
{
	return sysfs_emit(buf, "%d\n", lit);
}

static ssize_t lit_store(struct kobject *k, struct kobj_attribute *a, const char *buf, size_t n)
{
	return store(&lit, buf, n);
}

static struct kobj_attribute rest_attr = __ATTR_RW(rest);
static struct kobj_attribute lit_attr = __ATTR_RW(lit);
static struct attribute *attrs[] = { &rest_attr.attr, &lit_attr.attr, NULL };
static const struct attribute_group group = { .attrs = attrs };

static struct clk *get(struct device_node *np, unsigned int id)
{
	struct of_phandle_args a = { .np = np, .args_count = 1, .args = { id } };

	return of_clk_get_from_provider(&a);
}

static void put_all(void)
{
	/* not the two fast sources: clk_get_parent() takes no reference */
	struct clk **all[] = { &osc, &axi_src, &axi_root, &ahb_src, &ahb_root, &pixel };
	int i;

	for (i = 0; i < ARRAY_SIZE(all); i++)
		if (!IS_ERR_OR_NULL(*all[i]))
			clk_put(*all[i]);
}

static int __init imx7_rest_init(void)
{
	struct device_node *np = of_find_compatible_node(NULL, NULL, "fsl,imx7d-ccm");
	bool asked = rest;
	int r;

	if (!np)
		return -ENODEV;
	if (!axi_div || axi_div > 64)
		return -EINVAL;
	osc = get(np, IMX7D_OSC_24M_CLK);
	axi_src = get(np, IMX7D_MAIN_AXI_ROOT_SRC);
	axi_root = get(np, IMX7D_MAIN_AXI_ROOT_DIV);
	ahb_src = get(np, IMX7D_AHB_CHANNEL_ROOT_SRC);
	/* the divider that makes ahb_root_clk: the bindings name it _DIV, _CLK is not a clock */
	ahb_root = get(np, IMX7D_AHB_CHANNEL_ROOT_DIV);
	pixel = get(np, IMX7D_LCDIF_PIXEL_ROOT_CLK);
	of_node_put(np);
	/* a number the driver does not use comes back as no clock at all, and every call on that succeeds */
	if (IS_ERR_OR_NULL(osc) || IS_ERR_OR_NULL(axi_src) || IS_ERR_OR_NULL(axi_root) || IS_ERR_OR_NULL(ahb_src) ||
	    IS_ERR_OR_NULL(ahb_root)) {
		put_all();
		return -ENODEV;
	}
	/* back to whatever the buses run from now */
	axi_fast = clk_get_parent(axi_src);
	ahb_fast = clk_get_parent(ahb_src);
	axi_fast_rate = clk_get_rate(axi_root);
	ahb_fast_rate = clk_get_rate(ahb_root);
	if (!axi_fast || !ahb_fast || !axi_fast_rate || !ahb_fast_rate || clk_is_match(axi_fast, osc) || clk_is_match(ahb_fast, osc)) {
		put_all();
		return -EBUSY;
	}
	/* a display that is on already: its pixel clock runs. Not known: taken as on */
	if (!IS_ERR_OR_NULL(pixel))
		lit = __clk_is_enabled(pixel);
	pr_info("imx7_rest: axi %s <- %s, %s %lu Hz (%lu with a display on), ahb %s <- %s, %s %lu Hz, display %s\n",
		__clk_get_name(axi_src), __clk_get_name(axi_fast), __clk_get_name(axi_root), axi_fast_rate,
		DIV_ROUND_UP(axi_fast_rate, axi_div), __clk_get_name(ahb_src), __clk_get_name(ahb_fast), __clk_get_name(ahb_root),
		ahb_fast_rate, lit ? "on" : "off");
	anatop = syscon_regmap_lookup_by_compatible("fsl,imx7d-anatop");
	if (IS_ERR(anatop))
		anatop = NULL;
	/* the board may have slept before the module came */
	plls_back();
	if (ddr)
		ddrc = ioremap(DDRC, 0x1000);
	if (ddrc)
		pwrctl = readl(ddrc + PWRCTL);
	rest = false;
	r = platform_driver_register(&rest_driver);
	if (r)
		goto out;
	rest_dev = platform_device_register_simple("imx7-rest", PLATFORM_DEVID_NONE, NULL, 0);
	if (IS_ERR(rest_dev)) {
		r = PTR_ERR(rest_dev);
		goto out_driver;
	}
	dir = kobject_create_and_add("imx7_rest", kernel_kobj);
	if (!dir) {
		r = -ENOMEM;
		goto out_dev;
	}
	r = sysfs_create_group(dir, &group);
	if (r)
		goto out_dir;
	r = register_pm_notifier(&woke_nb);
	if (r)
		goto out_dir;
	r = fb_register_client(&blanked_nb);
	if (r)
		goto out_pm;
	mutex_lock(&lock);
	rest = asked;
	r = apply();
	mutex_unlock(&lock);
	if (!r)
		return 0;
	fb_unregister_client(&blanked_nb);
out_pm:
	unregister_pm_notifier(&woke_nb);
out_dir:
	kobject_put(dir);
out_dev:
	platform_device_unregister(rest_dev);
out_driver:
	platform_driver_unregister(&rest_driver);
out:
	if (ddrc)
		iounmap(ddrc);
	put_all();
	return r;
}

static void __exit imx7_rest_exit(void)
{
	fb_unregister_client(&blanked_nb);
	unregister_pm_notifier(&woke_nb);
	kobject_put(dir);
	platform_device_unregister(rest_dev);
	platform_driver_unregister(&rest_driver);
	mutex_lock(&lock);
	rest = false;
	asleep = false;
	apply();
	mutex_unlock(&lock);
	if (ddrc)
		iounmap(ddrc);
	put_all();
}

module_param(rest, bool, 0444);
MODULE_PARM_DESC(rest, "rest from the start");
module_param(axi_div, uint, 0444);
MODULE_PARM_DESC(axi_div, "main AXI divided by this while a display is on (default 4)");
module_param(ddr, uint, 0444);
MODULE_PARM_DESC(ddr, "at rest the memory controller rests the memory by itself: 1 self-refresh, 2 power-down, 8 clock stopped (default 0xb)");
module_init(imx7_rest_init);
module_exit(imx7_rest_exit);
MODULE_LICENSE("GPL");
MODULE_DESCRIPTION("i.MX 7: slow bus clocks while the board rests");
