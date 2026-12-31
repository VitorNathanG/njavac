import java.io.IOException;
import java.io.OutputStream;

interface AnonymousClassesTask {
    AnonymousClassesTask NEGATE = new AnonymousClassesTask() {
        public int run(int value) {
            return -value;
        }
    };

    int run(int value);

    default AnonymousClassesTask twice() {
        return new AnonymousClassesTask() {
            public int run(int value) {
                return AnonymousClassesTask.this.run(AnonymousClassesTask.this.run(value));
            }
        };
    }
}

public class AnonymousClasses {
    private int calls;
    static int order;

    // The body can use a field that is declared later.
    final int early = new Object() {
        int read() {
            return late + 1;
        }
    }.read();
    int late = 5;

    static int step(String name) {
        System.out.println(name + " " + order);
        return order++;
    }

    static abstract class Announcing {
        final long total;

        Announcing(int first, long second) {
            total = first * 10 + second;
            System.out.println("superclass " + describe());
        }

        Announcing(Object label) {
            this(1, 2);
            System.out.println("label " + label);
        }

        abstract String describe();
    }

    class Inner {
        int read() {
            return calls;
        }

        int fromTwoLevelsOut() {
            return new Inner() {
                int read() {
                    return super.read() + 100;
                }
            }.read();
        }

        class Deep {
            int read() {
                return calls * 10 + Inner.this.read();
            }
        }

        int deep() {
            return new Deep() {
                int read() {
                    calls++;
                    return super.read() + 1;
                }
            }.read();
        }
    }

    static void constructorArguments(final String text) {
        byte small = 3;
        Announcing first = new Announcing(small + step("first"), step("second")) {
            final int initialized = step("initializer");

            {
                step("block");
            }

            // The superclass constructor calls this method: the value of the variable is there.
            String describe() {
                return text + initialized + order;
            }
        };
        System.out.println(first.total + first.describe());
        new Announcing(null) {
            String describe() {
                return "null";
            }
        };
    }

    AnonymousClassesTask adder(int amount, long wide) {
        return new AnonymousClassesTask() {
            int own = amount;

            public int run(int value) {
                calls++;
                own += value;
                return (int) (own * wide);
            }
        };
    }

    int threeLevels(int first) {
        return new Object() {
            int second = first + 1;

            int outer(int third) {
                return new Object() {
                    int middle() {
                        return new Object() {
                            int inner() {
                                calls++;
                                return first * 100 + second * 10 + third;
                            }
                        }.inner();
                    }
                }.middle();
            }
        }.outer(3);
    }

    // The class in braces captures both parameters, and its superclass only the second one.
    static int ofLocalClass(int scale, int start) {
        class Counter {
            final int from;

            Counter(int from) {
                this.from = from;
            }

            int next() {
                return from + start;
            }
        }
        return new Counter(4) {
            int next() {
                return super.next() * scale;
            }
        }.next();
    }

    static void places(boolean flag) {
        for (Object o = new Object() {
            public String toString() {
                return "for " + flag;
            }
        }; order < 100; order = 100) {
            System.out.println(o);
        }
        Object[] all = {
            new Object() {
                public String toString() {
                    return "element";
                }
            },
            flag ? new Object() {
                public String toString() {
                    return "chosen";
                }
            } : "other"
        };
        System.out.println(all[0] + " " + all[1]);
        switch (new Object() {
            final int two = 2;
        }.two) {
            case 2:
                System.out.println("switch");
            default:
        }
        try {
            System.out.println("block");
        } finally {
            System.out.println(new Object() {
                public String toString() {
                    return "finally";
                }
            });
        }
        synchronized (new Object() {
        }) {
            System.out.println("synchronized");
        }
    }

    static int fail() throws IOException {
        throw new IOException("initializer");
    }

    static void exceptions() {
        try {
            new Object() {
                int value = fail();
            };
        } catch (IOException e) {
            System.out.println(e.getMessage());
        }
        try {
            throw new RuntimeException("text") {
                public String getMessage() {
                    return "own " + super.getMessage();
                }
            };
        } catch (RuntimeException e) {
            System.out.println(e.getMessage());
        }
    }

    static void ofLibrary() throws IOException {
        int[] sum = new int[1];
        OutputStream stream = new OutputStream() {
            public void write(int value) {
                sum[0] += value;
            }
        };
        stream.write(new byte[] {1, 2, 3});
        System.out.println(sum[0]);
    }

    static void members() {
        System.out.println(new Object() {
            static int shared = 4;
            static final int CONSTANT = 7;

            static int up() {
                return ++shared;
            }

            class Member {
                int read() {
                    return up() * CONSTANT;
                }
            }

            int read() {
                return new Member().read() + shared;
            }
        }.read());
    }

    static class Chained {
        final String text;

        Chained(Object source) {
            text = "" + source;
        }

        Chained(int value, long wide) {
            this(new Object() {
                public String toString() {
                    return "argument " + value + wide;
                }
            });
        }
    }

    class InnerChained extends Chained {
        InnerChained() {
            super(new Object() {
                public String toString() {
                    calls++;
                    return "outer " + late;
                }
            });
        }
    }

    static String localChained(int captured) {
        class Local extends Chained {
            Local() {
                super(new Object() {
                    public String toString() {
                        return "local " + captured;
                    }
                });
            }
        }
        return new Local().text;
    }

    public static void main(String[] args) throws IOException {
        AnonymousClasses object = new AnonymousClasses();
        System.out.println(object.early + " " + object.late);
        constructorArguments("text");
        AnonymousClassesTask adder = object.adder(3, 10L);
        System.out.println(adder.run(1) + " " + adder.twice().run(2) + " " + object.calls);
        System.out.println(AnonymousClassesTask.NEGATE.twice().run(9));
        System.out.println(object.threeLevels(1) + " " + object.calls);
        System.out.println(object.new Inner().deep() + " " + new Object() {
            int calls = 8;
        }.calls);
        System.out.println(object.new Inner().fromTwoLevelsOut());
        System.out.println(ofLocalClass(3, 6));
        places(args.length == 0);
        exceptions();
        ofLibrary();
        members();
        System.out.println(new Chained(1, 2L).text);
        System.out.println(object.new InnerChained().text);
        System.out.println(localChained(5));
        for (int i = 0; i < 3; i++) {
            int copy = i;
            Runnable task = new Runnable() {
                int runs;

                public void run() {
                    System.out.println(copy + " " + ++runs);
                }
            };
            task.run();
            task.run();
        }
    }
}
