// SPDX-License-Identifier: GPL-2.0
/*
 * i.MX 7: the bus clocks from the 24 MHz oscillator while the board has little to do.
 *
 * Mainline has no bus frequency driver for the i.MX 7, so the main AXI bus runs at 332 MHz and AHB at 135 MHz all the time.
 * Computing and memory do not use them: only what moves data through the buses gets slower (eMMC, SDIO, camera).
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
 * Through a suspend the buses are at rest in any case. That matters when something keeps a PLL on while Linux sleeps, as a Cortex-M4
 * with work of its own does: on the same board such a sleep took 99 mA with the buses at full speed and 65 mA with them at rest.
 *
 *   echo 1 > /sys/kernel/imx7_rest/rest     main AXI and AHB from the oscillator (24 MHz, IPG 12 MHz), memory rests by itself
 *   echo 0 > /sys/kernel/imx7_rest/rest     as they were when the module was loaded
 *   modprobe imx7-rest rest=1               rest from the start
 *   modprobe imx7-rest ddr=0                the clocks only (ddr=3: the memory rests, but its clock runs on)
 */
#include <linux/clk.h>
#include <linux/clk-provider.h>
#include <linux/io.h>
#include <linux/kobject.h>
#include <linux/math.h>
#include <linux/mfd/syscon.h>
#include <linux/module.h>
#include <linux/mutex.h>
#include <linux/of.h>
#include <linux/regmap.h>
#include <linux/suspend.h>
#include <linux/sysfs.h>
#include <dt-bindings/clock/imx7d-clock.h>

static struct clk *osc, *axi_src, *axi_fast, *ahb_src, *ahb_fast, *ahb_root;
static unsigned long ahb_fast_rate;
static bool resting;
static bool asleep;	/* at rest only for the time of a suspend */
static bool rest;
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

static int set(bool on)
{
	int r;

	if (on == resting)
		return 0;
	if (on) {
		r = clk_set_parent(axi_src, osc);
		if (r)
			return r;
		/* the source first: AHB must never be faster than it was */
		r = clk_set_parent(ahb_src, osc);
		if (!r)
			r = clk_set_rate(ahb_root, clk_get_rate(osc));
	} else {
		/* the divider first, for the same reason */
		r = clk_set_rate(ahb_root, clk_get_rate(osc) / DIV_ROUND_UP(clk_get_rate(ahb_fast), ahb_fast_rate));
		if (!r)
			r = clk_set_parent(ahb_src, ahb_fast);
		if (!r)
			r = clk_set_rate(ahb_root, ahb_fast_rate);
		if (!r)
			r = clk_set_parent(axi_src, axi_fast);
	}
	if (!r) {
		resting = on;
		ddr_set(on);
	}
	return r;
}

static int woke(struct notifier_block *nb, unsigned long event, void *p)
{
	mutex_lock(&lock);
	switch (event) {
	case PM_SUSPEND_PREPARE:
		/* at rest through every suspend: what stays on then (a PLL that a Cortex-M4 keeps) does not run the buses at full speed */
		if (!resting && !set(true))
			asleep = true;
		break;
	case PM_POST_SUSPEND:
		plls_back();
		if (asleep) {
			set(false);
			asleep = false;
		} else if (resting) {
			/* the boot loader's suspend code writes PWRCTL on the way down and up */
			ddr_set(true);
		}
		break;
	}
	mutex_unlock(&lock);
	return NOTIFY_OK;
}

static struct notifier_block woke_nb = { .notifier_call = woke };

static ssize_t rest_show(struct kobject *k, struct kobj_attribute *a, char *buf)
{
	return sysfs_emit(buf, "%d\n", resting);
}

static ssize_t rest_store(struct kobject *k, struct kobj_attribute *a, const char *buf, size_t n)
{
	bool on;
	int r = kstrtobool(buf, &on);

	if (r)
		return r;
	mutex_lock(&lock);
	r = set(on);
	mutex_unlock(&lock);
	return r ? r : n;
}

static struct kobj_attribute rest_attr = __ATTR_RW(rest);

static struct clk *get(struct device_node *np, unsigned int id)
{
	struct of_phandle_args a = { .np = np, .args_count = 1, .args = { id } };

	return of_clk_get_from_provider(&a);
}

static void put_all(void)
{
	/* not the two fast sources: clk_get_parent() takes no reference */
	struct clk **all[] = { &osc, &axi_src, &ahb_src, &ahb_root };
	int i;

	for (i = 0; i < ARRAY_SIZE(all); i++)
		if (!IS_ERR_OR_NULL(*all[i]))
			clk_put(*all[i]);
}

static int __init imx7_rest_init(void)
{
	struct device_node *np = of_find_compatible_node(NULL, NULL, "fsl,imx7d-ccm");
	int r;

	if (!np)
		return -ENODEV;
	osc = get(np, IMX7D_OSC_24M_CLK);
	axi_src = get(np, IMX7D_MAIN_AXI_ROOT_SRC);
	ahb_src = get(np, IMX7D_AHB_CHANNEL_ROOT_SRC);
	/* the divider that makes ahb_root_clk: the bindings name it _DIV, _CLK is not a clock */
	ahb_root = get(np, IMX7D_AHB_CHANNEL_ROOT_DIV);
	of_node_put(np);
	/* a number the driver does not use comes back as no clock at all, and every call on that succeeds */
	if (IS_ERR_OR_NULL(osc) || IS_ERR_OR_NULL(axi_src) || IS_ERR_OR_NULL(ahb_src) || IS_ERR_OR_NULL(ahb_root)) {
		put_all();
		return -ENODEV;
	}
	/* back to whatever the buses run from now */
	axi_fast = clk_get_parent(axi_src);
	ahb_fast = clk_get_parent(ahb_src);
	ahb_fast_rate = clk_get_rate(ahb_root);
	if (!axi_fast || !ahb_fast || !ahb_fast_rate || clk_is_match(axi_fast, osc) || clk_is_match(ahb_fast, osc)) {
		put_all();
		return -EBUSY;
	}
	pr_info("imx7_rest: axi %s <- %s, ahb %s <- %s, %s %lu Hz\n", __clk_get_name(axi_src), __clk_get_name(axi_fast),
		__clk_get_name(ahb_src), __clk_get_name(ahb_fast), __clk_get_name(ahb_root), ahb_fast_rate);
	anatop = syscon_regmap_lookup_by_compatible("fsl,imx7d-anatop");
	if (IS_ERR(anatop))
		anatop = NULL;
	/* the board may have slept before the module came */
	plls_back();
	if (ddr)
		ddrc = ioremap(DDRC, 0x1000);
	if (ddrc)
		pwrctl = readl(ddrc + PWRCTL);
	dir = kobject_create_and_add("imx7_rest", kernel_kobj);
	if (!dir) {
		r = -ENOMEM;
		goto out;
	}
	r = sysfs_create_file(dir, &rest_attr.attr);
	if (!r)
		r = register_pm_notifier(&woke_nb);
	if (!r && rest) {
		r = set(true);
		if (r)
			unregister_pm_notifier(&woke_nb);
	}
	if (!r)
		return 0;
	kobject_put(dir);
out:
	if (ddrc)
		iounmap(ddrc);
	put_all();
	return r;
}

static void __exit imx7_rest_exit(void)
{
	unregister_pm_notifier(&woke_nb);
	mutex_lock(&lock);
	set(false);
	mutex_unlock(&lock);
	kobject_put(dir);
	if (ddrc)
		iounmap(ddrc);
	put_all();
}

module_param(rest, bool, 0444);
MODULE_PARM_DESC(rest, "rest from the start");
module_param(ddr, uint, 0444);
MODULE_PARM_DESC(ddr, "at rest the memory controller rests the memory by itself: 1 self-refresh, 2 power-down, 8 clock stopped (default 0xb)");
module_init(imx7_rest_init);
module_exit(imx7_rest_exit);
MODULE_LICENSE("GPL");
MODULE_DESCRIPTION("i.MX 7: bus clocks from the oscillator while the board rests");
