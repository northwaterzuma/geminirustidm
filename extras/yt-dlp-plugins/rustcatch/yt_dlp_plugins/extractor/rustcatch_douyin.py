"""RustCatch yt-dlp extractor plugin: fix Douyin 403 by signing aweme/detail queries.

Upstream yt-dlp's DouyinIE sends an unsigned request to
``/aweme/v1/web/aweme/detail/``, which Douyin rejects with HTTP 403 / empty
``aweme_detail``, surfacing as ``Fresh cookies (not necessarily logged in) are
needed``. The real requirement is the ``x-secsdk-web-signature`` query
signature (plus ``aid=6383`` to unlock 1080p formats).

Algorithm verified against upstream PR yt-dlp/yt-dlp#17826 (viking1304):
  1. Obtain ``ttwid`` from ``POST https://www.douyin.com/ttwid/register``
  2. Obtain ``uifid`` from cookie or the ``x-tt-trace-host`` response header
  3. Sign: md5(f"{uifid}_{timestamp}_{salt}_{urlencoded_query}")

No login or browser cookies are required.

Layout note: this file lives at
``<yt-dlp dir>/plugins/rustcatch/yt_dlp_plugins/extractor/rustcatch_douyin.py``
and is loaded via ``--plugin-dirs <yt-dlp dir>/plugins``.
"""

import hashlib
import json
import time
import urllib.parse
import uuid

from yt_dlp.extractor.tiktok import DouyinIE as _DouyinIEBase
from yt_dlp.utils import ExtractorError, traverse_obj


class DouyinIE(_DouyinIEBase):
    _SEC_SALT = 'A96D855A08C0A9707F8BEF0D9A527E4E'
    _AID = 6383  # aweme_general
    _CSRF = uuid.uuid4().hex

    def _get_ttwid(self):
        self._request_webpage(
            f'{self._WEBPAGE_HOST}ttwid/register', None,
            data=json.dumps({
                'aid': self._AID,
                'service': 'www.douyin.com',
            }).encode(),
            headers={'content-type': 'application/json'},
        )
        cookie = self._get_cookies(self._WEBPAGE_HOST).get('ttwid')
        return cookie.value if cookie else None

    def _ensure_cookies(self):
        cookies = self._get_cookies(self._WEBPAGE_HOST)
        if not cookies.get('ttwid'):
            ttwid = self._get_ttwid()
            if not ttwid:
                raise ExtractorError('Douyin: unable to obtain ttwid cookie')
            self._set_cookie('.douyin.com', 'ttwid', ttwid)
        if not cookies.get('passport_csrf_token'):
            self._set_cookie('.douyin.com', 'passport_csrf_token', self._CSRF)

    def _get_uifid(self):
        names = ('uifid', 'uifid_temp', 'uifidtemp', 'UIFID', 'UIFID_TEMP', 'UIFIDTEMP')
        uifid = traverse_obj(self._get_cookies(self._WEBPAGE_HOST), (names, 'value'), get_all=False)
        if not uifid:
            urlh = self._request_webpage(self._WEBPAGE_HOST, None)
            uifid = urlh.headers.get('x-tt-trace-host')
        if not uifid:
            raise ExtractorError('Douyin: unable to obtain uifid from cookies or response headers')
        return uifid

    def _sign_query(self, query):
        uifid = self._get_uifid()
        timestamp = str(int(time.time()))
        query = {**query, 'uifid': uifid, 'timestamp': timestamp}
        encoded_query = urllib.parse.urlencode(query)
        signature = hashlib.md5(
            f'{uifid}_{timestamp}_{self._SEC_SALT}_{encoded_query}'.encode()).hexdigest()
        return {**query, 'x-secsdk-web-signature': signature}

    def _real_extract(self, url):
        video_id = self._match_id(url)
        self._ensure_cookies()
        detail = traverse_obj(self._download_json(
            'https://www.douyin.com/aweme/v1/web/aweme/detail/', video_id,
            'Downloading web detail JSON', 'Failed to download web detail JSON',
            query=self._sign_query({'aweme_id': video_id, 'aid': self._AID}),
            fatal=False), ('aweme_detail', {dict}))
        if not detail:
            raise ExtractorError(
                'Douyin: aweme detail unavailable even with signed request '
                '(site may have changed its signature scheme)',
                expected=True)
        return {**self._parse_aweme_video_app(detail), 'http_headers': {'Referer': self._WEBPAGE_HOST}}
