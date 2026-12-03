#define _GNU_SOURCE
#include <fcntl.h>
#include <signal.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/resource.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

static void fail(const char *message) {
    perror(message);
    exit(EXIT_FAILURE);
}

static long long now_us(void) {
    struct timespec time;
    if (clock_gettime(CLOCK_MONOTONIC, &time) != 0) {
        fail("clock_gettime");
    }
    return time.tv_sec * 1000000LL + time.tv_nsec / 1000;
}

static long microseconds(struct timeval time) {
    return time.tv_sec * 1000000L + time.tv_usec;
}

static void sample(char *const command[], bool record, int input, int sink,
                   const char *stage, bool detailed, bool resources) {
    struct rusage parent_before, parent_after;
    if (detailed && getrusage(RUSAGE_SELF, &parent_before) != 0) {
        fail("getrusage before");
    }
    long long start = now_us();
    pid_t child = fork();
    if (child < 0) {
        fail("fork");
    }
    if (child == 0) {
        if (dup2(input, STDIN_FILENO) < 0 || dup2(sink, STDOUT_FILENO) < 0) {
            _exit(126);
        }
        execv(command[0], command);
        _exit(127);
    }

    siginfo_t info;
    if (waitid(P_PID, child, &info, WEXITED | WNOWAIT) != 0) {
        fail("waitid");
    }
    long long wall_us = now_us() - start;
    unsigned long long cpu_ns = 0;
    unsigned long long runqueue_ns = 0;
    unsigned long long slices = 0;
    if (record) {
        char stat_path[80];
        snprintf(stat_path, sizeof stat_path, "/proc/%ld/schedstat", (long)child);
        FILE *stat = fopen(stat_path, "r");
        if (!stat) {
            fail("open schedstat");
        }
        if (fscanf(stat, "%llu %llu %llu", &cpu_ns, &runqueue_ns, &slices) != 3) {
            fprintf(stderr, "Invalid schedstat for child %ld\n", (long)child);
            exit(EXIT_FAILURE);
        }
        fclose(stat);
    }

    int status;
    struct rusage usage;
    if (wait4(child, &status, 0, &usage) < 0) {
        fail("wait4");
    }
    if (!WIFEXITED(status) || WEXITSTATUS(status) != 0) {
        fprintf(stderr, "%s failed during profiling (wait status %d)\n", command[0], status);
        exit(EXIT_FAILURE);
    }
    if (detailed) {
        if (getrusage(RUSAGE_SELF, &parent_after) != 0) {
            fail("getrusage after");
        }
        long parent_user = microseconds(parent_after.ru_utime) - microseconds(parent_before.ru_utime);
        long parent_system = microseconds(parent_after.ru_stime) - microseconds(parent_before.ru_stime);
        printf("%s\t%lld\t%ld\t%ld\t%llu\t%llu\t%llu\t%ld\t%ld",
               stage, wall_us, microseconds(usage.ru_utime), microseconds(usage.ru_stime),
               cpu_ns, runqueue_ns, slices, parent_user, parent_system);
        if (resources) {
            printf("\t%ld\t%ld\t%ld\t%ld\t%ld", usage.ru_minflt, usage.ru_majflt,
                   usage.ru_nvcsw, usage.ru_nivcsw, usage.ru_maxrss);
        }
        putchar('\n');
    } else if (record) {
        printf("%lld\t%ld\t%ld\t%llu\t%llu\t%llu\n", wall_us,
               microseconds(usage.ru_utime), microseconds(usage.ru_stime),
               cpu_ns, runqueue_ns, slices);
    }
}

static void rewind_input(int input) {
    if (lseek(input, 0, SEEK_SET) < 0) {
        fail("rewind fixture input");
    }
}

int main(int argc, char *argv[]) {
    bool resources = argc == 8 && strcmp(argv[7], "--resources") == 0;
    bool detailed = resources || (argc == 8 && strcmp(argv[7], "--detailed") == 0);
    if ((argc != 7 && !detailed) || (strcmp(argv[5], "mixed") != 0 && strcmp(argv[5], "isolated") != 0)) {
        fprintf(stderr, "Usage: %s BINARY MODEL SHA256 INPUT mixed|isolated SAMPLES [--detailed|--resources]\n", argv[0]);
        return EXIT_FAILURE;
    }
    char *end;
    long samples = strtol(argv[6], &end, 10);
    if (*end != '\0' || samples < 1 || samples > 100000) {
        fprintf(stderr, "Sample count must be 1 through 100000\n");
        return EXIT_FAILURE;
    }
    char *inference[] = {argv[1], "neural-expanded", "git", "--status", "128",
                         "--model", argv[2], "--sha256", argv[3], NULL};
    char *embedded_inference[] = {argv[1], "neural-expanded", "git", "--status", "128",
                                  "--embedded", "--sha256", argv[3], NULL};
    char **inference_command = strcmp(argv[2], "--embedded") == 0
        ? embedded_inference : inference;
    char *deterministic[] = {argv[1], "analyze", "git", "--status", "128", NULL};
    char *control[] = {"/bin/true", NULL};
    char *capture[] = {argv[1], "run", "--", "/bin/true", NULL};
    int input = open(argv[4], O_RDONLY | O_CLOEXEC);
    int sink = open("/dev/null", O_WRONLY | O_CLOEXEC);
    if (input < 0 || sink < 0) {
        fail("open fixture streams");
    }

    bool mixed = strcmp(argv[5], "mixed") == 0;
    if (detailed) {
        fputs("stage\twall_us\tuser_us\tsystem_us\tsched_cpu_ns\trunqueue_ns\tslices\tparent_user_us\tparent_system_us", stdout);
        if (resources) {
            fputs("\tminor_faults\tmajor_faults\tvoluntary_switches\tinvoluntary_switches\tmax_rss_kib", stdout);
        }
        putchar('\n');
    } else {
        puts("wall_us\tuser_us\tsystem_us\tsched_cpu_ns\trunqueue_ns\tslices");
    }
    for (long i = 0; i < samples; i++) {
        if (mixed) {
            rewind_input(input);
            sample(deterministic, detailed, input, sink, "deterministic", detailed, resources);
        }
        rewind_input(input);
        sample(inference_command, true, input, sink, "inference", detailed, resources);
        if (mixed) {
            sample(control, detailed, input, sink, "launch_control", detailed, resources);
            sample(capture, detailed, input, sink, "successful_capture", detailed, resources);
        }
    }
    close(input);
    close(sink);
}
