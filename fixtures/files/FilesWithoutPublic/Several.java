class FilesFirst {
    FilesSecond next() {
        return new FilesSecond();
    }
}

class FilesSecond {
    FilesThird next() {
        return new FilesThird(this);
    }
}

class FilesThird {
    final String value;

    FilesThird(FilesSecond previous) {
        value = previous == null ? "none" : "third";
    }
}
