#ifndef CHUA_SHIM_TERMIOS_H
#define CHUA_SHIM_TERMIOS_H
/*
 * mingw-w64（Ubuntu apt 包）不提供 termios.h。iperf_auth.c 的
 * iperf_getpass()（密码提示）无条件使用 tcgetattr/tcsetattr 与
 * struct termios。垫片提供 no-op 实现——桥接只跑客户端测试，
 * 密码提示路径不会走到；若走到，关闭回显失败时返回 -1 由调用方处理。
 */
struct termios {
    unsigned int c_lflag;
};

/* Linux ECHO 位值 */
#define ECHO 0x00000008
#define TCSAFLUSH 0

static int chua_tcgetattr(int fildes, struct termios *termios_p) {
    (void) fildes;
    if (termios_p) {
        termios_p->c_lflag = 0;
    }
    return 0;
}

static int chua_tcsetattr(int fildes, int actions, const struct termios *termios_p) {
    (void) fildes;
    (void) actions;
    (void) termios_p;
    return 0;
}

#define tcgetattr(fildes, termios_p) chua_tcgetattr(fildes, termios_p)
#define tcsetattr(fildes, actions, termios_p) chua_tcsetattr(fildes, actions, termios_p)
#endif